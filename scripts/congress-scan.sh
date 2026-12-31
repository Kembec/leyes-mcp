#!/bin/bash
# HEAD of each numbered PDF of the archive, 1 per second, one connection; resumes from its own log.
# usage: congress-scan.sh DATA_DIR
cd "${1:?usage: congress-scan.sh DATA_DIR}/coverage/_congreso" || exit 1
base=https://www.leyes.congreso.gob.pe/Documentos
touch heads.tsv
{ seq 1 1780 | awk '{printf "DecretosLegislativos/%05d\n",$1}'; seq 32760 -1 1 | awk '{printf "Leyes/%05d\n",$1}'; } > wanted.txt
while :; do
  awk -F'\t' 'NR==FNR{seen[$1]=1;next} !($1 in seen)' heads.tsv wanted.txt | head -200 > batch.txt
  [ -s batch.txt ] || { echo "done $(date +%FT%T)"; exit 0; }
  awk -v b="$base" '{printf "url = \"%s/%s.pdf\"\noutput = \"/dev/null\"\n",b,$1}' batch.txt > batch.conf
  curl -sS -I --rate 1/s -m 30 -A 'leyes-mcp/0.1' -w '%{url_effective}\t%{http_code}\t%header{content-length}\n' -K batch.conf 2>>scan.err > batch.out
  sed -E "s#^$base/##; s#\.pdf\t#\t#" batch.out | awk -F'\t' '$2==200||$2==404' >> heads.tsv
  if awk -F'\t' '$2!=200&&$2!=404{bad++} END{exit !(bad>5)}' batch.out; then echo "stopped: unexpected answers $(date +%FT%T)"; cut -f2 batch.out | sort | uniq -c; exit 2; fi
done
