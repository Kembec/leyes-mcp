# leyes-mcp

**English** · [Español](README.es.md)

An MCP server with the text of Peruvian law. Your assistant asks in everyday words or with a citation, and gets the
literal article, whether it is in force and which source says so, and the link to the original document. When it does not
hold a norm, it says so instead of filling the gap.

It is one Rust binary and one data file: it answers on your computer, with no internet connection. Questions and answers
are in Spanish.

> This is not legal advice and not an official edition. Before you make a decision, open the link in the answer and check
> the original document.

## An example

Someone asks "My neighbour's dog bit me, who pays the doctor?". The assistant calls `search_law` and adds in `also` how
the law would put it:

```json
{
  "query": "me mordió el perro de la vecina, quién paga el doctor",
  "also": ["responsabilidad por daño causado por animal"],
  "limit": 1
}
```

Answer:

```text
1. Decreto Legislativo 295, art. 1979
LIBRO VII: FUENTES DE LAS OBLIGACIONES > SECCIÓN SEXTA: Responsabilidad Extracontractual
CÓDIGO CIVIL | vigente (según Norma actualizada de El Peruano, edición del 2025-01-23.) | publicada: fecha desconocida | texto consolidado | https://diariooficial.elperuano.pe/Normas/obtenerDocumento?idNorma=60
Responsabilidad por daño causado por
animal
Artículo 1979.- El dueño de un animal o aquel
que lo tiene a su cuidado debe reparar el daño que
éste cause, aunque se haya perdido o extraviado, a
no ser que pruebe que el evento tuvo lugar por obra
o causa de un tercero.

Corte de los datos: 2026-12-31
```

The same answer also comes as JSON in `structuredContent`.

## Installation

You build it from source: there are no published binaries and no public server. The repository does not carry the texts
of the norms either, so you assemble your own data file.

You need `git`, [rustup](https://rustup.rs) (it installs the Rust version pinned in `rust-toolchain.toml`) and a C
compiler.

### 1. Build

```bash
git clone https://github.com/Kembec/leyes-mcp
cd leyes-mcp
cargo build --release --bins
```

### 2. Gather the texts

The minimum source is the updated editions of El Peruano, the official gazette. On macOS, with `jq` and the Xcode command
line tools:

```bash
scripts/elperuano-updated.sh data
```

It makes one request per second and, if it is cut, it goes on where it stopped. On another system, leave the files like
this:

| Path in `data/raw/elperuano-updated/` | Content |
|---|---|
| `catalogue.json` | the response of `https://diariooficial.elperuano.pe/Normas/consultarNormasActualizadas` |
| `txt/<IdNorma>.txt` | the UTF-8 text of the PDF at `https://diariooficial.elperuano.pe/Normas/obtenerDocumento?idNorma=<IdNorma>`, with a form feed (`\f`) between pages |
| `retrieved_at` | the download date, `yyyy-mm-dd` |

Download at most one document per second and stay out of the paths that the site's `robots.txt` disallows; they are listed
in [docs/contract.md](docs/contract.md).

### 3. Assemble the data file

```bash
target/release/leyes-build --data data --out leyes.data --only elperuano
```

When it ends it prints how many norms and articles went in, and what it left out and why.

### 4. Register it in your MCP client

The server speaks over stdio. In clients that use `mcpServers`, with absolute paths:

```json
{
  "mcpServers": {
    "leyes": {
      "command": "/path/to/leyes-mcp/target/release/leyes-mcp",
      "args": ["--data", "/path/to/leyes-mcp/leyes.data"]
    }
  }
}
```

In Claude Code:

```bash
claude mcp add leyes -- /path/to/leyes-mcp/target/release/leyes-mcp --data /path/to/leyes-mcp/leyes.data
```

Without `--data`, the server uses the `LEYES_DATA` variable and, if it is not set, the `leyes.data` file next to the
binary.

## Tools

| Tool | What it answers | Parameters |
|---|---|---|
| `search_law` | ranked articles for a question or a few words, with a literal snippet | `query`; optional: `also`, `limit` (6, up to 20), `norm`, `rank`, `from`, `to`, `status`, `jurisdiction` |
| `read_law` | the literal text of a citation ("art. 1351 del Código Civil", "Ley 29733, art. 14") or of a whole norm, in parts | `citation`; optional: `offset`, `limit` (6000 bytes, up to 40,000) |
| `trace_law` | which norms modify, repeal, add to, regulate or cite another one, and which ones it affects, with the text that says so | `citation`; optional: `relation` |
| `law_coverage` | which norms are held and which are missing, by rank and period | optional: `rank`, `from`, `to`, `jurisdiction` |

All of them are read-only, and their answers end with the cut date of the data.

**Use `also` when the question comes from a person.** It takes up to four ways of saying the same thing in the terms of
the law. In the example above, without `also`, the first result is an article about wells between neighbours.

### How to read the status

| It says | It means |
|---|---|
| `vigente (según …)` | in force according to the source named, on the date of that edition, not today |
| `derogada` | repealed: the source, or the norm that repeals it, says so |
| `vigencia no confirmada` | no loaded source supports a status |

Warnings (`Aviso:`) tell you when to check a text with more care. It may stand as first published, without later
amendments, come from an image, or be an unofficial copy. `no la tengo` ("I do not hold it") does not
mean that the norm does not exist.

## Where the texts come from

| Source | What it adds |
|---|---|
| [Updated editions of El Peruano](https://diariooficial.elperuano.pe/Normas) | texts with their amendments already included; they take priority over the other sources |
| [crafter-research/legalize-pe](https://github.com/crafter-research/legalize-pe) | open collection of national and regional norms; they come in with an unconfirmed status |
| [El Peruano search](https://busquedas.elperuano.pe) | norms by publication date, as first published |
| [Digital archive of Congress](https://www.leyes.congreso.gob.pe) | scanned laws, among them the oldest; if a text was read from the image, the answer warns that it may contain errors |

**SPIJ, the legal database of the Ministry of Justice, is not queried.** A norm that is only there will not be in your data.
Part of the texts in `legalize-pe` names SPIJ as its origin, as of June 2026, and the answer says so.

### Add the other sources

They are added to the updated editions. Without `--only elperuano`, `leyes-build` requires `legalize-pe`; the other two
are optional.

```bash
# legalize-pe, at the version reviewed in docs/contract.md
git clone https://github.com/crafter-research/legalize-pe data/raw/legalize-pe
git -C data/raw/legalize-pe checkout 45109e4b9e01

# El Peruano search: index and texts
cargo build --release --locked --manifest-path crates/ingest/Cargo.toml
crates/ingest/target/release/leyes-ingest --data data backfill

# Congress archive: macOS only, with jq, zstd and the Xcode command line tools
mkdir -p data/coverage/_congreso
scripts/congress-scan.sh data
scripts/congress-ledger.sh data
scripts/congress-archive.sh data

# Data file with everything gathered
target/release/leyes-build --data data --out leyes.data
```

The El Peruano and Congress downloads make one request per second and take hours. If one is cut short, run the same
command again and it continues. The other `leyes-ingest` commands, including the daily update, are in
[crates/ingest/README.md](crates/ingest/README.md).

To use the norms as they arrive, `scripts/refresh.sh data 6` builds `data/leyes.data` every 6 hours until a period
passes without new texts. It replaces the file in use only if at least 78 of the 90 development questions still find
their article and no more than 1 % of the articles is lost since its last run.

## HTTP server

```bash
target/release/leyes-mcp --data leyes.data --http 127.0.0.1:8080
```

It serves MCP over Streamable HTTP at `POST /mcp`, without sessions or event streams, and its state at `GET /healthz`.

**Do not expose it directly to the internet.** It has no TLS and does not cut off a client that sends its body very
slowly. Put a proxy in front that adds TLS and receives the whole request before passing it on.
[edge/](edge/README.md) is one for Cloudflare Workers.

| Limit | Value | Changed with |
|---|---|---|
| Requests per client (IPv4, or IPv6 /64 block) | 60 per minute, up to 20 in a row; then `429` | `--per-minute`, `--burst` |
| Threads and waiting queue | 4 and 64; with the queue full, `503` | `--threads`, `--queue` |
| Request body | 32 KiB, one message per request | fixed |
| Text per `read_law` call | 12,000 bytes | fixed |
| Different citations read per call | 8; the answer says when some are left out | fixed |

- `LEYES_ALLOWED_ORIGINS`: allowed browser origins, separated by commas. Without it, every request with an `Origin`
  header gets `403`.
- `LEYES_EDGE_KEY`: if you set it, the proxy must send that secret in `X-Edge-Key`; without it, `403`.
- `--trust-proxy`: identifies the client by `CF-Connecting-IP`. Turn it on only if your proxy overwrites that header;
  otherwise anyone can make it up and avoid the limit.

## Limitations

- With only the updated editions of El Peruano, norms carry no publication date: `from` and `to` return no results.
- Search compares words, not meanings. An everyday question can miss without `also`; the reason is in
  [decision 0001](docs/decisions/0001-lexical-search-without-embeddings.md).
- `law_coverage` gives a percentage only for ranks that have an official catalogue loaded.

## Figures

Measured on 31 December 2026 on a GitHub runner with Apple Silicon, by [measure.yml](.github/workflows/measure.yml):

| Texts loaded | Norms with text | Articles | Data file | Typical search | With `also` | Memory |
|---|---|---|---|---|---|---|
| Updated editions of El Peruano | 237 | 21,030 | 10.5 MB | 2.2 ms | 5.8 ms | 20 MB |
| Those and `legalize-pe` | 21,058 | 175,843 | 148 MB | 4.8 ms | 11 ms | 105 to 125 MB |

Most of that memory is the data file mapped by the system, which takes it back when it needs it. The binary is 1.3 MB.

### Questions it had never seen

The 60 questions in [eval/test.jsonl](eval/test.jsonl) were written apart and kept hidden from whoever built the search.
It answered them once, on 31 December 2026, with every source loaded, and this is what it got right:

| Kind of question | Total | Without `also` | With `also` |
|---|---|---|---|
| Everyday | 24 | 5 | 23 |
| Professional | 12 | 10 | 10 |
| Citation of an article | 14 | 10 | 10 |
| Which norm applies now | 6 | 6 | 6 |
| Citation of an article or norm that does not exist | 4 | 4 | 4 |
| **All** | **60** | **35** | **53** |

`read_law` did not answer the four missed citations with another article: it said it did not hold one text, and asked
which norm the other three were. Short forms such as "C.T." were added after that, so these questions no longer measure anything new. The wordings
in `also` were written by a language model that saw only the questions: [eval/test-also.jsonl](eval/test-also.jsonl).

### Questions used to develop it

Right answers to the 90 questions in [eval/dev.jsonl](eval/dev.jsonl), with the updated editions of El Peruano:

| Kind of question | Total | Without `also` | With `also` |
|---|---|---|---|
| Everyday | 36 | 23 | 32 |
| Professional | 18 | 15 | 15 |
| Citation of an article | 21 | 18 | 18 |
| Which norm applies now | 9 | 9 | 9 |
| Citation of an article or norm that does not exist | 6 | 6 | 6 |
| **All** | **90** | **71** | **80** |

A right answer has the expected article among the first five results; for a citation, it reads the right article, and for
one that does not exist, it says so. **These questions were used to develop the search: the result does not predict how
it will answer new ones.**

To repeat the measurement without `also`:

```bash
target/release/leyes-eval target/release/leyes-mcp leyes.data eval/dev.jsonl --misses
```

## Development

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

The record format, the sources allowed and the acceptance criteria are in [docs/contract.md](docs/contract.md).

## License and rights

- **Code**: [MIT](LICENSE), © 2026 Kembec.
- **Official texts**: they have no copyright. Legislative Decree 822, art. 9, letter b, excludes official texts of a
  legislative, administrative or judicial nature, "sin perjuicio de la obligación de respetar los textos y citar la
  fuente" (without prejudice to the duty to respect the texts and cite the source). If you reuse them, do not alter them,
  and cite the source that comes with each answer.
- **legalize-pe**: part of the texts comes from this collection, which has its own
  [MIT license](https://github.com/crafter-research/legalize-pe/blob/main/LICENSE). If you distribute a data file assembled
  with it, include that notice.
