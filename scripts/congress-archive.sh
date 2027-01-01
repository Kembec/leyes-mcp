#!/bin/bash
# Downloads the scanned PDFs of the Peruvian Congress digital archive and reads them with macOS Vision.
# Usage: congress-archive.sh DATA_DIR
# One connection, at most 1 request per second, resumable. Output in DATA_DIR/raw/congreso/:
#   <folder>.jsonl  one line per norm      missing.tsv  404 answers
#   wanted.txt      optional work order (<folder>/<NNNNN> per line)
# Stop it with `kill <pid of this script>`; run it again to resume.
set -u
[ $# -eq 1 ] || { echo "usage: $0 DATA_DIR" >&2; exit 64; }
source_dir=$(cd "$(dirname "$0")/.." && pwd)/tools/ocr
mkdir -p "$1/raw/congreso" || exit 1
data=$(cd "$1" && pwd)
out=$data/raw/congreso
base=https://www.leyes.congreso.gob.pe/Documentos
batch_size=${BATCH_SIZE:-100}
last_law=30940

log() { echo "$(date +%FT%T) $*"; }

lock=$out/archive.lock
if ! (set -C; echo $$ > "$lock") 2>/dev/null; then
  owner=$(cat "$lock")
  if kill -0 "$owner" 2>/dev/null; then log "already running with pid $owner" >&2; exit 1; fi
  echo $$ > "$lock"
fi

tmp=$(mktemp -d "${TMPDIR:-/tmp}/congress.XXXXXX") || exit 1
# Readers for the next batch: three at full speed while there is less work than cores, two in the background if not.
choose_readers() {
  if [ "$(sysctl -n vm.loadavg | awk -v cores="$(sysctl -n hw.ncpu)" '{gsub(",",".",$2); print ($2+0 < cores+0)}')" = 1 ]; then
    workers=3; export OCR_IDLE_MACHINE=1
  else
    workers=2; unset OCR_IDLE_MACHINE
  fi
}

kill_tree() {
  local child
  for child in $(ps -axo pid=,ppid= | awk -v p="$1" '$2==p{print $1}'); do kill_tree "$child"; kill "$child" 2>/dev/null; done
}
cleanup() {
  kill_tree $$
  rm -f "$tmp"/*.pdf "$tmp"/*.txt "$tmp"/*.tsv "$tmp"/*.conf "$tmp"/fifo
  rmdir "$tmp/append.lock" 2>/dev/null
  rmdir "$tmp"
  rm -f "$lock"
}
trap cleanup EXIT
trap 'log "stopped by signal"; exit 143' INT TERM HUP

ocr=$out/congress-ocr
if [ ! -x "$ocr" ] || [ "$source_dir/main.swift" -nt "$ocr" ]; then
  swiftc -O "$source_dir/main.swift" -o "$ocr" || exit 1
fi

wanted=$out/wanted.txt
if [ ! -s "$wanted" ]; then
  wanted=$tmp/default-order.txt
  {
    seq "$last_law" -1 1 | awk '{printf "Leyes/%05d\n",$1}'
    heads=$data/coverage/_congreso/heads.tsv
    [ -f "$heads" ] && awk -F'\t' '$1 ~ /^DecretosLegislativos\// && $2==200 {print $1}' "$heads" | sort -r
  } > "$wanted"
fi

# Keys already handled. A line cut by an abrupt stop is dropped so the file stays valid.
done_keys=$tmp/done.txt
touch "$out/missing.tsv" "$done_keys"
for file in "$out/Leyes.jsonl" "$out/DecretosLegislativos.jsonl"; do
  [ -s "$file" ] || continue
  perl -e 'open F,"+<",$ARGV[0] or die; my ($good,$pos)=(0,0); while(<F>){$pos+=length; $good=$pos if /\n\z/} truncate F,$good' "$file"
  sed -nE 's/^\{"folder":"([A-Za-z]+)","number":([0-9]+),.*/\1 \2/p' "$file" | awk '{printf "%s/%05d\n",$1,$2}' >> "$done_keys"
done
cut -f1 "$out/missing.tsv" >> "$done_keys"

# append_record KEY LAST_MODIFIED OCR_LINE
append_record() {
  local key=$1 pdf record
  pdf=$tmp/${key/\//_}.pdf
  record=$(printf '%s' "$3" | jq -c \
    --arg folder "${key%/*}" --arg number "${key#*/}" --arg url "$base/$key.pdf" \
    --arg sha "$(shasum -a 256 "$pdf" | cut -d' ' -f1)" --arg bytes "$(stat -f %z "$pdf")" \
    --arg modified "$2" --arg today "$(date +%F)" \
    '{folder:$folder, number:($number|sub("^0+";"")|tonumber), url:$url, sha256:$sha, bytes:($bytes|tonumber),
      last_modified:$modified, retrieved_at:$today, pages:(.pages // [])} + (if .error then {error} else {} end)') || return 1
  until mkdir "$tmp/append.lock" 2>/dev/null; do perl -e 'select(undef,undef,undef,0.05)'; done
  printf '%s\n' "$record" >> "$out/${key%/*}.jsonl"
  echo "$key" >> "$done_keys"
  rmdir "$tmp/append.lock"
  rm -f "$pdf"
}

# read_share FILE: lines of "pdf<TAB>key<TAB>last_modified"
read_share() {
  local line path name row
  cut -f1 "$1" | "$ocr" | while IFS= read -r line; do
    path=$(printf '%s' "$line" | jq -r .path)
    name=${path##*/}; name=${name%.pdf}
    row=$(awk -F'\t' -v k="${name/_//}" '$2==k{print $3}' "$1")
    append_record "${name/_//}" "$row" "$line"
  done
}

download() {
  local code key modified curl_pid bad=0 blocked=0
  awk -v b="$base" -v t="$tmp" '{f=$1; sub("/","_",f); printf "url = \"%s/%s.pdf\"\noutput = \"%s/%s.pdf\"\n",b,$1,t,f}' \
    "$tmp/batch.txt" > "$tmp/curl.conf"
  : > "$tmp/got.tsv"
  rm -f "$tmp/fifo"; mkfifo "$tmp/fifo" || exit 1
  # Results go through stderr, which curl does not buffer, so a block stops the batch at once.
  curl -s --rate 1/s -m 180 -A 'leyes-mcp/0.1' \
    -w '%{stderr}%{http_code}\t%{url_effective}\t%header{last-modified}\n' -K "$tmp/curl.conf" >/dev/null 2>"$tmp/fifo" &
  curl_pid=$!
  while IFS=$'\t' read -r code key modified; do
    key=${key#"$base"/}; key=${key%.pdf}
    case $code in
      200)
        if [ "$(head -c 4 "$tmp/${key/\//_}.pdf" 2>/dev/null)" = '%PDF' ]; then
          printf '%s\t%s\t%s\n' "$tmp/${key/\//_}.pdf" "$key" "$modified" >> "$tmp/got.tsv"
        else bad=$((bad+1)); log "not a PDF: $key"; fi ;;
      404)
        printf '%s\t404\t%s\n' "$key" "$(date +%F)" >> "$out/missing.tsv"; echo "$key" >> "$done_keys"; missed=$((missed+1)) ;;
      403|418|429) log "blocked: HTTP $code on $key"; blocked=1; kill "$curl_pid" 2>/dev/null; break ;;
      *) bad=$((bad+1)); log "unexpected answer $code on $key" ;;
    esac
  done < "$tmp/fifo"
  wait "$curl_pid" 2>/dev/null
  [ "$blocked" -eq 0 ] && [ "$bad" -le 5 ]
}

log "start pid $$"
while :; do
  awk 'FILENAME==ARGV[1]{seen[$1]=1;next} !($1 in seen)' "$done_keys" "$wanted" | head -n "$batch_size" > "$tmp/batch.txt"
  [ -s "$tmp/batch.txt" ] || { log "done"; exit 0; }
  missed=0 healthy=0
  download && healthy=1
  if [ -s "$tmp/got.tsv" ]; then
    choose_readers
    for i in $(seq 0 $((workers-1))); do
      awk -v n="$workers" -v i="$i" '(NR-1)%n==i' "$tmp/got.tsv" > "$tmp/share$i.tsv"
      read_share "$tmp/share$i.tsv" &
    done
    wait
    # A PDF that took its reader down is retried alone, then recorded as unreadable.
    while IFS=$'\t' read -r path key modified; do
      [ -f "$path" ] || continue
      line=$(echo "$path" | "$ocr")
      append_record "$key" "$modified" "${line:-{\"error\":\"reader crashed\"\}}"
    done < "$tmp/got.tsv"
  fi
  rm -f "$tmp"/*.pdf
  log "batch: $(wc -l < "$tmp/got.tsv" | tr -d ' ') read, $missed missing"
  [ "$healthy" -eq 1 ] || { log "stopped: blocked or too many unexpected answers"; exit 2; }
  [ -s "$tmp/got.tsv" ] || [ "$missed" -gt 0 ] || { log "stopped: no progress"; exit 2; }
done
