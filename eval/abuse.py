"""Requests made to exhaust the server: how long each takes and how much it returns.

Usage: abuse.py SERVER DATA
"""
import json
import subprocess
import sys
import time

WORDS = ("ley estado norma decreto persona derecho plazo articulo servicio publico nacional peru ministerio entidad caso "
         "autoridad presente regimen general sistema proceso tribunal juez contrato trabajo sociedad bien fecha registro "
         "resolucion ")
MOST_SECONDS = 3
MOST_CHARACTERS = 200_000

server = subprocess.Popen([sys.argv[1], "--data", sys.argv[2]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
failed = []


def ask(name, tool, **arguments):
    call = {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": arguments}}
    start = time.time()
    server.stdin.write(json.dumps(call) + "\n")
    server.stdin.flush()
    answer = server.stdout.readline()
    seconds = time.time() - start
    print(f"{name}: {1000 * seconds:.0f} ms, {len(answer)} characters")
    if not answer or seconds > MOST_SECONDS or len(answer) > MOST_CHARACTERS:
        failed.append(name)


turned = [WORDS[k:] + WORDS[:k] for k in (30, 60, 90, 120)]
# The first request also reads the file from the disk: it is not counted.
ask("warm up", "search_law", query=WORDS)
failed.clear()
ask("plain question", "search_law", query="contrato")
ask("one citation fifty times", "search_law", query=WORDS + "CPC;" * 50)
ask("150 citations", "search_law", query=WORDS + "".join(f"art. {n} del CC;" for n in range(1, 150)))
ask("five long wordings", "search_law", query=WORDS, also=turned)
ask("a filter nothing meets", "search_law", query=WORDS, also=turned, **{"from": "1901-01-01", "to": "1901-01-02"})
ask("the longest reading", "read_law", citation="CPC;" * 120, limit=40000)
ranges = " ".join(f"a {61 * n}" for n in range(2, 60))
ask("ranges of articles", "read_law", citation=f"arts. 1 {ranges} del Código Civil")
ask("endless numeral as norm", "search_law", query="a b", norm="1." * 16000)
ask("endless numeral as question", "search_law", query="1." * 1990)
server.stdin.close()
server.wait()
if failed:
    sys.exit("too slow or too large: " + ", ".join(failed))
