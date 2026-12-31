# 0001 — Lexical search, no embeddings

**Status:** accepted, 2026-12-31.

## Decision

`search_law` ranks with BM25F over articles, a table that maps everyday words to legal ones, and a second
pass that reads the best fifty articles in full. It does not use embeddings. A client that wants another
wording sends it in `also`; the rankings are joined by position.

## Why

Static embeddings (a multilingual Model2Vec model, cut to 64, 128 and 256 dimensions, 8 bits per value) were
measured against the 54 everyday and professional questions of `eval/dev.jsonl` over the official updated
texts. Figures are questions answered within five results.

| Ranking | Everyday, of 36 | Professional, of 18 |
|---|---|---|
| Lexical | 21 | 14 |
| Embeddings alone, 256 dimensions | 6 | 11 |
| Joined, weight 0.1 | 21 | 14 |
| Joined, weight 0.25 | 17 | 14 |
| Joined, weight 0.5 | 13 | 14 |

The bar was four more questions answered. No weight gained one, and they would have added 4 to 14 MB to the
file.

## When to look again

A contextual model runs at query time and costs hundreds of megabytes of memory. It would be worth measuring
if everyday questions stay under the target after the lexicon and `also`, and only as an optional file.
