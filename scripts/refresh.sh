#!/bin/bash
# Builds the data file again as the downloads bring norms, and puts it in use only if it still answers well.
# Usage: refresh.sh DATA_DIR [HOURS]   once, or every HOURS until no download is left running
# FLOOR: questions of eval/dev.jsonl, out of 90, that must find their article among the first five (78).
set -uo pipefail
data=$(cd "${1:?usage: refresh.sh DATA_DIR [HOURS]}" && pwd) || exit 64
hours=${2:-}
root=$(cd "$(dirname "$0")/.." && pwd)
bin=$root/target/release
next=$data/leyes.next
floor=${FLOOR:-78}

log() { echo "$(date +%FT%T) $*"; }

downloading() {
  local file
  for file in norm/_state/elperuano/backfill.pid raw/congreso/archive.lock coverage/_congreso/scan.pid; do
    [ -s "$data/$file" ] && kill -0 "$(cat "$data/$file")" 2>/dev/null && return 0
  done
  return 1
}

# Questions that found their article among the first five.
found() {
  "$bin/leyes-eval" "$bin/leyes-mcp" "$1" "$root/eval/dev.jsonl" --also "$root/eval/dev-also.jsonl" |
    awk '{for (i = 1; i < NF; i++) if ($i == "five") {sum += $(i + 1); seen = 1}} END {if (seen) print sum}'
}

refresh() {
  local report hits
  rm -f "$next" "$next".tmp-*
  report=$(nice -n 10 "$bin/leyes-build" --data "$data" --out "$next" 2>&1) || { log "build failed: ${report##*$'\n'}"; return 1; }
  hits=$(found "$next")
  if [ -z "$hits" ] || [ "$hits" -lt "$floor" ]; then
    log "not used: ${hits:-no} answers in five, $floor needed; left in $next"
    return 1
  fi
  # Servers that are running keep the file they opened.
  mv -f "$next" "$data/leyes.data"
  log "in use: $hits answers in five, $(echo "$report" | awk '$1 == "articles:" {print $2}') articles"
}

while :; do
  last=1; downloading && last=
  refresh; result=$?
  [ -z "$hours" ] || [ -n "$last" ] && exit "$result"
  sleep $((hours * 3600))
done
