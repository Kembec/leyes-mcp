# Edge gateway

A Cloudflare Worker that stands in front of the `leyes-mcp` server, which runs in a Cloudflare Container. It refuses abusive traffic and forwards the rest.

## Routes

| Route | Behaviour |
| --- | --- |
| `POST /mcp` | MCP over Streamable HTTP, without sessions |
| `OPTIONS /mcp` | CORS preflight, any origin (no cookies or credentials exist) |
| `GET /healthz` | State of the gateway; it does not wake the container |
| `GET /` | Short description and repository link |

## Limits

- Body of at most 32 KiB, `application/json`, one message per request (no batches).
- 240 tokens per minute for each client (IPv4 address or IPv6 /64); a `tools/call` costs 3, anything else 1. Hosted assistants send many people through few addresses, so a lower limit would refuse them.
- Answers above 512 KiB are dropped: no honest one comes near.
- 1200 requests per minute for all clients together.
- Both rate limits are approximate and counted separately in each Cloudflare location.
- The server applies its own limit too: start it with `--per-minute 120 --burst 40`, above what the gateway lets through.
- One container instance of type `lite`, asleep after 5 minutes without traffic.
- 10 seconds to answer, including a cold start.
- `tools/call` results are cached for one day. The Cache API has no effect on `workers.dev`, so a custom domain is needed.

Questions and addresses are not logged.

## Test

```sh
bun install
bun test
bun run typecheck
```

## Deploy

Requires the Workers Paid plan.

1. Build the `linux/amd64` image on a machine or CI runner that has Docker, and push it with `wrangler containers push`. No local Docker is needed afterwards, because the configuration names an image that already exists in the registry.
2. In `wrangler.jsonc` replace `<ACCOUNT_ID>`, `<IMAGE_TAG>`, `<DATA_VERSION>` and `<REPO_URL>`. The image must start `leyes-mcp --http 0.0.0.0:8080 --trust-proxy --per-minute 120 --burst 40`.
3. `bunx wrangler secret put EDGE_KEY` (a long random value; the Worker hands it to the container as `LEYES_EDGE_KEY`).
4. `bun run deploy`

## Turn it off

Set `ENABLED` to `"false"` and deploy: `/mcp` answers 503 with `Retry-After` and the container goes to sleep. Requests to the Worker are still billed; to stop them, remove its route or domain.

The instance cap bounds the container cost. It does not bound Worker requests, which are billed even when refused.
