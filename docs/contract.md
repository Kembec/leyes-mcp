# leyes-mcp: contract between ingestion, engine and evaluation

Goal: an agent gets the exact, citable text of any Peruvian norm we hold, knows whether it is in force, and is told
plainly when we do not hold it. "Complete" is a measured number against an official denominator, never a claim.

## 1. Record (one JSON object per line, `data/norm/<source>/*.jsonl.zst`)

| Field | Type | Meaning |
|---|---|---|
| `id` | string | canonical: `pe:<rank>:<number>` lower case, e.g. `pe:ley:29733`, `pe:dleg:295`, `pe:ds:003-2013-jus`, `pe:const:1993`. A collision appends `:<yyyy-mm-dd>` |
| `rank` | enum (an organic law keeps `rank: ley_org` but its id is `pe:ley:<n>`: they share numbering) | `const, ley, ley_org, rl, dleg, dley, du, ds, dsext, rs, rm, rvm, rd, res, ord_reg, ord_mun, acuerdo, tc, other` |
| `number`, `title`, `issuer` | string | as printed by the source |
| `jurisdiction` | string | `pe` or ISO 3166-2 (`pe-cus`) |
| `published` | `yyyy-mm-dd` or null | null when unknown, never guessed |
| `status` | enum | `in_force, repealed, unknown` |
| `status_basis` | string or null | what supports it: source field, or the id of the repealing norm. Without basis, `unknown` |
| `consolidated` | bool or null | true: text already includes later amendments; false: text as originally published |
| `source`, `source_url`, `retrieved_at`, `sha256` | string | provenance of `text` |
| `text_quality` | enum | `native, ocr, none` |
| `text` | string or null | verbatim, UTF-8 NFC, markdown structure allowed. Never invented, never summarised |

Same `id` from two sources: both records are kept; the engine picks by `consolidated`, then `native`, then newest
`retrieved_at`, and reports the other as alternate source.

## 2. Coverage ledger (`data/coverage/<rank>.jsonl.zst`)

One line per norm that officially exists, from an official catalogue: `{id, rank, number, published, title, catalogue_url, have}`
with `have` in `text, metadata, missing`. This is the denominator. The MCP exposes it.

## 3. Sources allowed

- `crafter-research/legalize-pe` (MIT; pin the commit).
- `busquedas.elperuano.pe` (robots.txt: `Allow: /`), by date, 2008 onwards.
- `diariooficial.elperuano.pe`: official updated texts. Catalogue `/Normas/consultarNormasActualizadas`, text
  `/Normas/obtenerDocumento?idNorma=N`. **Preferred text for every norm it holds** (`consolidated: true`). robots.txt
  disallows `/Normas/NLactualizada`, `/NormasElperuano/`, `/EdicionDigital/`, `/DatosAbiertos/` and others: never fetched.
- `www.leyes.congreso.gob.pe`: catalogue of norms with rank of law since 1904.
- SPIJ: **not fetched directly**. Its search and full holdings belong to paid subscribers. No embedded credential, no
  walking of ids, no login. A gap that only SPIJ fills stays `missing` in the ledger.

At most 1 request per second per host, one connection, resumable, stop on 403/418/429. Generic User-Agent
(`leyes-mcp/0.1`), with no personal data.

## 4. Tools exposed (stdio MCP, four, small answers)

| Tool | Answers |
|---|---|
| `search_law` | question or keywords to ranked articles: citation, literal snippet, status, date |
| `read_law` | citation in Spanish as people write it ("art. 1351 del Código Civil", "Ley 29733, art. 14") to verbatim text |
| `trace_law` | what modifies, repeals, regulates or cites a norm or article, with the literal evidence |
| `law_coverage` | what we hold and what we do not, by rank and period, with the cut date |

Every answer carries: citation, status with its basis, publication date, source URL, corpus cut date. When status is
`unknown` or the text is not consolidated, the answer says so.

## 5. Acceptance

| Measure | Gate |
|---|---|
| Citation resolution, held-out set | 100 % right norm and article, or an explicit "not held" |
| Search, held-out set | hit@5 at or above 90 %; the measured value is reported whatever it is |
| Verbatim | 100 % of sampled returned text is a substring of the source record |
| Latency on a Mac, warm | search p50 under 5 ms, p99 under 25 ms |
| Start to first answer | under 100 ms |
| Resident memory at rest | under 60 MB |
| Runtime | one binary plus one data file, no network needed to answer |

A gate that is not met is reported with its number, never lowered.

## 6. Known defects of the open corpus (measured 2026-12-31, commit 45109e4b9e01)

- `status` reads `in_force` in all 11,045 national files. It is not evidence: import as `unknown`; set `in_force` or
  `repealed` only from the text's own notes or from the norm that repeals it.
- Not every file is a norm. 161 come from lpderecho.pe and include third-party commentary (example:
  `pe/ARTICULO-1-CODIGO-CIVIL-2023.md`, `rank: articulo`). Commentary is excluded from the index and from coverage. A real
  norm copied from a third party is used only when no other source has it, and the answer says it is an unofficial copy.
- `source` is sometimes a folded YAML scalar (`>-`, 1,184 files): use a YAML parser.
- 9,467 files name SPIJ as origin, as of June 2026. That provenance and cut date travel with every answer.
- File counts are not norm counts: deduplicate by `id` before filling `have`.
- Before measuring search, check that the Constitution and the main codes are complete: articles held against articles expected.
- `last_updated: 2024-01-01` together with a note such as "version resumida" marks about 40 summarised texts (Ley 26702,
  28044, 30364 among them). A summary is not the law: `text: null`, `text_quality: none`.
- `LEY-27444-2001` holds the 2019 TUO, with other article numbers. The TUO in force is DS 006-2026-JUS (2026-04-30), which
  repeals DS 004-2019-JUS.
- Codes are split across files (`DLEG-CIVIL-1984` and `DLEG-CIVIL-2-1984`): join by article, each with its source.
