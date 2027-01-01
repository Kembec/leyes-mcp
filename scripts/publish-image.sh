#!/bin/bash
# Builds the linux/amd64 image of the server without Docker and moves a Cloud Run service to it, with a check
# before any traffic moves and a way back if the check after it fails.
# Usage: PROJECT=.. REGION=.. REPOSITORY=REGION-docker.pkg.dev/PROJECT/REPO SERVICE=.. publish-image.sh PROGRAM DATA_FILE
set -euo pipefail

usage() { echo "publish-image: $*" >&2; exit 64; }
[ $# -eq 2 ] || usage "usage: publish-image.sh PROGRAM DATA_FILE"
for name in PROJECT REGION REPOSITORY SERVICE; do
  [ -n "${!name:-}" ] || usage "the variable $name is required"
done
for tool in crane gcloud curl tar; do
  command -v "$tool" >/dev/null || usage "the command $tool is missing"
done
program=$1
data=$2
# distroless cc-debian12:nonroot of 2027-01-01, by digest so that the same files give the same image.
base=gcr.io/distroless/cc-debian12@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f
[ -f "$program" ] || usage "no program at $program"
# Magic, 64 bits, little endian, and e_machine 62 at byte 18: any other build would only fail once deployed.
elf=$(od -An -tx1 -N20 "$program" | tr -d ' \n')
[ "${elf:0:12}" = 7f454c460201 ] && [ "${elf:36:4}" = 3e00 ] || usage "$program is not an x86-64 ELF"
[ -s "$data" ] || usage "the data file $data is empty or missing"

work=$(mktemp -d)
moved=""
previous=""
cleanup() {
  status=$?
  trap - EXIT
  # Traffic that moved and was not proven goes back, whether the check failed or the run was cut short.
  if [ -n "$moved" ]; then
    echo "publish-image: returning the traffic to $previous" >&2
    traffic "$previous" >&2 || echo "publish-image: FAILED to return it, run: ${back[*]}" >&2
    status=1
  fi
  rm -f "$work/data/leyes.data" "$work/program/leyes-mcp" "$work/data.tar" "$work/program.tar" "$work/body"
  for dir in "$work/data" "$work/program" "$work"; do
    [ ! -d "$dir" ] || rmdir "$dir"
  done
  exit "$status"
}
trap cleanup EXIT
trap 'exit 143' INT TERM HUP

run() { gcloud run "$@" --project="$PROJECT" --region="$REGION"; }
traffic() { run services update-traffic "$SERVICE" --to-revisions="$1" --quiet; }

# The same bytes from the same file, so a layer already in the registry is not sent again.
layer() { # source name_in_image layer mode
  local dir=$work/$3 flags
  mkdir "$dir"
  cp "$1" "$dir/$2"
  chmod "$4" "$dir/$2"
  TZ=UTC touch -t 200001010000 "$dir/$2"
  if tar --version 2>/dev/null | grep -q 'GNU tar'; then
    flags=(--owner=0 --group=0 --numeric-owner)
  else
    flags=(--uid 0 --gid 0 --uname '' --gname '' --no-xattrs --no-mac-metadata)
  fi
  COPYFILE_DISABLE=1 tar --format=ustar "${flags[@]}" -C "$dir" -cf "$work/$3.tar" "$2"
}
layer "$data" leyes.data data 0644
layer "$program" leyes-mcp program 0755

digest_of_stdin() { if command -v sha256sum >/dev/null; then sha256sum; else shasum -a 256; fi; }
version=$(cat "$program" "$data" | digest_of_stdin | cut -c1-12)
tagged=$REPOSITORY/leyes-mcp:$version

# The entrypoint of edge/Dockerfile, one flag for each argument.
entry=()
for arg in /leyes-mcp --data /leyes.data --http 0.0.0.0:8080 --trust-proxy --per-minute 120 --burst 40; do
  entry+=("--entrypoint=$arg")
done
crane mutate "$base" --platform linux/amd64 \
  --append "$work/data.tar" --append "$work/program.tar" "${entry[@]}" \
  --user nonroot --exposed-ports 8080/tcp -t "$tagged"
digest=$(crane digest "$tagged")
image=$REPOSITORY/leyes-mcp@$digest

# One line for each traffic entry: tag,url,revision,percent.
entries() {
  run services describe "$SERVICE" --flatten='status.traffic[]' \
    --format='csv[no-heading](status.traffic.tag,status.traffic.url,status.traffic.revisionName,status.traffic.percent)'
}
# Read before the update: the whole split, which may have more than one revision.
previous=$(entries | awk -F, '$4 > 0 {printf "%s%s=%s", sep, $3, $4; sep = ","}')
[ -n "$previous" ] || { echo "publish-image: no revision of $SERVICE is serving" >&2; exit 1; }
back=(gcloud run services update-traffic "$SERVICE" "--to-revisions=$previous" "--project=$PROJECT" "--region=$REGION")

run services update "$SERVICE" --image="$image" --no-traffic --tag=next --quiet
next=$(entries | awk -F, '$1 == "next" {print $2 "," $3}')
next_url=${next%,*}
revision=${next#*,}
[ -n "$next_url" ] && [ -n "$revision" ] || { echo "publish-image: the tag next has no URL or revision" >&2; exit 1; }

url=$(run services describe "$SERVICE" --format='value(status.url)')
# A service account must name the audience and a person may not. The token reaches curl on stdin: arguments are visible
# to the whole machine.
token=$(gcloud auth print-identity-token --audiences="$url" --project="$PROJECT" 2>/dev/null) ||
  token=$(gcloud auth print-identity-token --project="$PROJECT")
headers() { printf 'header = "Authorization: Bearer %s"\n' "$token"; }
ask() { # url request
  local code
  : > "$work/body"
  code=$(headers | curl -sS -K - --max-time 60 -o "$work/body" -w '%{http_code}' \
    -H 'Content-Type: application/json' -H 'Accept: application/json, text/event-stream' --data "$2" "$1/mcp") || return 1
  [ "$code" = 200 ] && grep -q '"result" *:' "$work/body" && ! grep -q '"isError" *: *true' "$work/body" && return 0
  echo "publish-image: $1 answered $code without a good result" >&2
  return 1
}
smoke() {
  ask "$1" '{"jsonrpc":"2.0","id":1,"method":"tools/list"}' &&
    ask "$1" '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"law_coverage","arguments":{}}}'
}

smoke "$next_url" || { echo "publish-image: $revision failed its check; the traffic did not move" >&2; exit 1; }
# Set before the call: one that fails halfway may have moved the traffic.
moved=yes
traffic "$revision=100"
smoke "$url" || { echo "publish-image: $revision failed its check at $url" >&2; exit 1; }
moved=""

echo "image: $image"
echo "revision: $revision"
echo "way back: ${back[*]}"
echo "DATA_VERSION=$version"
