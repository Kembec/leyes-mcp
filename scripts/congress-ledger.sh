#!/bin/bash
# Turns the scan of the Congress archive into coverage ledgers: one line per numbered norm it holds.
# A number the archive lacks is not proof that the norm does not exist, so it is not listed.
# usage: congress-ledger.sh DATA_DIR
set -euo pipefail
data=${1:?usage: congress-ledger.sh DATA_DIR}
heads=$data/coverage/_congreso/heads.tsv
ledger() { # folder rank
  awk -F'\t' -v folder="$1" -v rank="$2" '$2 == 200 && index($1, folder "/") == 1 {
    file = substr($1, length(folder) + 2); number = file + 0
    printf "{\"id\":\"pe:%s:%d\",\"rank\":\"%s\",\"number\":\"%d\",\"published\":null,\"title\":null,", rank, number, rank, number
    printf "\"catalogue_url\":\"https://www.leyes.congreso.gob.pe/Documentos/%s/%s.pdf\",\"have\":\"missing\"}\n", folder, file
  }' "$heads" | sort -u | zstd -q -f -o "$data/coverage/$2-congress.jsonl.zst"
}
ledger Leyes ley
ledger DecretosLegislativos dleg
