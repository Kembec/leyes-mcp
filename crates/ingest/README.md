# leyes-ingest

Downloads Peruvian legal norms published in El Peruano: metadata first, then text by rank.
One connection, about one request per second; it stops on HTTP 403, 418, 429 or a non-data answer.

## Build

    cargo build --release --locked

## Commands

Run `leyes-ingest [--data DIR] <command>`; `DIR` defaults to `data`.

| Command | What it does |
|---|---|
| `index --from 202611 --to 202601` | Metadata per month, newest first (`--from` is the newest) |
| `text --tiers 1 --year 2026` | Text of pending norms; tier 1 is law rank |
| `verify --sample 5 --year 2026` | Refetches pages and checks the stored text is literal |
| `backfill` | Full index, then text by tier, then records and coverage |
| `update` | Recent months again, new texts, records and coverage |
| `build` | Records and coverage from what is on disk, no network |

## Daily update

Run `leyes-ingest update` once a day. Only one network process can hold the lock, so it
exits with an error while a backfill is running.

## Resuming

Run the same command again. Finished months are skipped, an unfinished month continues from
`norm/_state/elperuano/index/*.part`, and stored texts are not requested twice
(`norm/_state/elperuano/text/*.len` marks the last complete write).

## Long run

    nohup leyes-ingest backfill > backfill.log 2>&1 &

`text` and `backfill` stop when the data directory passes 8 GB.
