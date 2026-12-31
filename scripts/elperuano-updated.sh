#!/bin/bash
# Downloads the updated editions of norms that El Peruano publishes, and extracts their text with macOS PDFKit.
# Usage: elperuano-updated.sh DATA_DIR
# One connection, at most 1 request per second, resumable: what is already in txt/ is not asked for again.
# To refresh everything, start from a DATA_DIR without raw/elperuano-updated/.
set -euo pipefail
[ $# -eq 1 ] || { echo "usage: $0 DATA_DIR" >&2; exit 64; }
source_file=$(cd "$(dirname "$0")/.." && pwd)/tools/pdftext/main.swift
out=$1/raw/elperuano-updated
site=https://diariooficial.elperuano.pe/Normas
agent=leyes-mcp/0.1
mkdir -p "$out/txt" "$out/pdf"

extract=$out/pdftext
if [ ! -x "$extract" ] || [ "$source_file" -nt "$extract" ]; then swiftc -O "$source_file" -o "$extract"; fi

[ -s "$out/catalogue.json" ] || {
  # The answer carries a picture per norm, tens of megabytes that are not needed.
  curl -sSf -m 900 -A "$agent" "$site/consultarNormasActualizadas" -o "$out/catalogue.part"
  jq -ce 'if length > 0 then map({IdNorma, Titulo, NroNorma, Materia, NroOrden}) else empty end' \
    "$out/catalogue.part" > "$out/catalogue.slim"
  mv "$out/catalogue.slim" "$out/catalogue.json"
  rm "$out/catalogue.part"
}

failed=0
for id in $(jq -r '.[].IdNorma' "$out/catalogue.json"); do
  [ -s "$out/txt/$id.txt" ] && continue
  sleep 1
  code=$(curl -s -m 180 -A "$agent" -w '%{http_code}' -o "$out/pdf/$id.pdf" "$site/obtenerDocumento?idNorma=$id") || code=000
  case $code in
    403|418|429) echo "blocked: HTTP $code on $id" >&2; exit 2 ;;
  esac
  if [ "$code" = 200 ] && "$extract" "$out/pdf/$id.pdf" > "$out/txt/$id.part"; then
    mv "$out/txt/$id.part" "$out/txt/$id.txt"
  else
    echo "no text for $id (HTTP $code)" >&2
    failed=$((failed + 1))
  fi
done
date -u +%FT%TZ > "$out/retrieved_at"
echo "$(find "$out/txt" -name '*.txt' | wc -l | tr -d ' ') texts, $failed without one"
