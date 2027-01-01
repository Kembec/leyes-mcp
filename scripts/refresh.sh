#!/bin/bash
# Builds the data file again as the downloads bring norms, and puts it in use only if it still answers well.
# Usage: refresh.sh DATA_DIR [HOURS]   once, or every HOURS until a period passes without new texts
# FLOOR: questions of eval/dev.jsonl, out of 90, that must find their article among the first five (78).
set -uo pipefail
data=$(cd "${1:?usage: refresh.sh DATA_DIR [HOURS]}" && pwd) || exit 64
hours=${2:-}
floor=${FLOOR:-78}
case $floor in [1-9] | [1-8][0-9] | 90) ;; *) echo "FLOOR goes from 1 to 90" >&2; exit 64 ;; esac
case $hours in "" | [1-9] | [1-9][0-9]) ;; *) echo "HOURS goes from 1 to 99" >&2; exit 64 ;; esac
root=$(cd "$(dirname "$0")/.." && pwd)
bin=$root/target/release
next=$data/leyes.next
# Articles of the last file this script put in use.
kept=$data/refresh.articles
lock=$data/refresh.lock

log() { echo "$(date +%FT%T) $*"; }

if ! mkdir "$lock" 2>/dev/null; then
  owner=$(cat "$lock/pid" 2>/dev/null)
  log "already running, or cut short: pid ${owner:-unknown}; if it is not alive, remove $lock" >&2
  exit 1
fi
trap 'rm -f "$lock/pid" "$lock/started"; rmdir "$lock"' EXIT
trap 'exit 143' INT TERM HUP
echo $$ > "$lock/pid"

# Whether a text arrived after the last build began.
arrived() {
  [ -n "$(find "$data/norm" "$data/raw" -type f -name '*.jsonl*' -newer "$lock/started" 2>/dev/null | head -n 1)" ]
}

# Questions that found their article among the first five. Nothing if the evaluation did not reach its end.
found() {
  local table
  table=$("$bin/leyes-eval" "$bin/leyes-mcp" "$1" "$root/eval/dev.jsonl" --also "$root/eval/dev-also.jsonl") || return 1
  echo "$table" | awk '{for (i = 1; i < NF; i++) if ($i == "five") sum += $(i + 1)} END {print sum + 0}'
}

refresh() {
  local report articles before hits
  touch "$lock/started"
  rm -f "$next" "$next".tmp-*
  report=$(nice -n 10 "$bin/leyes-build" --data "$data" --out "$next" 2>&1) || { log "build failed: ${report##*$'\n'}"; return 1; }
  articles=$(echo "$report" | awk '$1 == "articles:" {print $2}')
  before=$(cat "$kept" 2>/dev/null) || { before=0; log "first run: no earlier number of articles to compare with"; }
  # A few articles fewer is a text read better; more than 1 % is a source that was lost.
  if [ "${articles:-0}" -lt $((before - before / 100)) ] || [ "${articles:-0}" -eq 0 ]; then
    log "not used: ${articles:-0} articles, there were $before; left in $next"
    return 1
  fi
  hits=$(found "$next") || { log "not used: the evaluation failed; left in $next"; return 1; }
  if [ "$hits" -lt "$floor" ]; then
    log "not used: $hits answers in five, $floor needed; left in $next"
    return 1
  fi
  # Servers that are running keep the file they opened.
  mv -f "$next" "$data/leyes.data" || { log "could not replace $data/leyes.data"; return 1; }
  echo "$articles" > "$kept"
  log "in use: $hits answers in five, $articles articles"
}

refresh
result=$?
while [ -n "$hours" ]; do
  sleep $((hours * 3600)) &
  wait $!
  arrived || { log "no new texts in $hours hours"; break; }
  refresh
  result=$?
done
exit "$result"
