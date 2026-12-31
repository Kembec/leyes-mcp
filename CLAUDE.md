# leyes-mcp

MCP server for Peruvian law: exact article text, whether it is in force and why, and what is missing. One Rust
binary and one data file; it answers without a network.

## Layout

| Path | What it holds |
|---|---|
| `crates/engine` | data file format, index, citation parser, search and reading |
| `crates/segment` | text of a norm to citable articles, by byte range |
| `crates/build` | sources to `leyes.data` |
| `crates/server` | MCP over stdio and over HTTP with limits |
| `crates/eval` | accuracy, latency and memory, measured from outside |
| `crates/ingest`, `scripts/`, `tools/ocr` | downloaders and the reader of scanned laws (macOS) |
| `edge/` | public gateway: limits, cache and switch in front of the HTTP server |
| `lexicon/` | names of norms and everyday words for legal terms |
| `docs/contract.md` | authority: record format, sources allowed, acceptance gates |

## Commands

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release --bins
target/release/leyes-build --data data --out leyes.data
target/release/leyes-eval target/release/leyes-mcp leyes.data eval/dev.jsonl --misses
cd edge && bun install && bun test && bun run typecheck
```

## What is not obvious

- `data/` is not in the repository. Sources and their rules (one request per second, no paid or closed source) are in
  `docs/contract.md`.
- A returned text is always a literal piece of its source. Fixes to a text go in the reader of that source, never in
  the answer.
- `in_force` needs a basis. Without one the status is `unknown` and the answer says so.
- `eval/dev.jsonl` is for development. A figure measured on it is not a claim about new questions.
- The lexicon is general: a row that only helps one question of the evaluation does not belong in it.
- The HTTP server has no timeout for a slow body: it goes behind a proxy that buffers requests, such as `edge/`.
