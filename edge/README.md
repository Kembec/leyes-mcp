# Edge gateway

A Cloudflare Worker in front of the `leyes-mcp` server, which runs as a private Cloud Run service. It refuses abusive traffic, answers what it can by itself, and stops for the day before the monthly free tier of Cloud Run runs out.

```
client -> Worker: limits, cache, daily budget -> Cloud Run: private, asleep when nobody asks
```

Only the Worker can call the service: Google refuses any other caller, and does not bill what it refuses.

## Routes

| Route | Behaviour |
| --- | --- |
| `POST /mcp` | MCP over Streamable HTTP, without sessions |
| `OPTIONS /mcp` | CORS preflight, any origin (no cookies or credentials exist) |
| `GET /healthz` | State of the gateway; it does not wake the server |
| `GET /` | Short description and repository link |

## Limits

- Body of at most 32 KiB, `application/json`, one message per request (no batches).
- 240 tokens per minute for each client (IPv4 address or IPv6 /64); a `tools/call` costs 3, anything else 1. Hosted assistants send many people through few addresses, so a lower limit would refuse them.
- 1200 requests per minute for all clients together. Both rate limits are approximate and counted where the Worker runs, which `placement` keeps near the service.
- Answers above 512 KiB are dropped: no honest one comes near.
- 20 seconds to answer, including a cold start.
- Answers to `tools/call`, `tools/list` and `initialize` are cached for one day. The Cache API has no effect on `workers.dev`, so a custom domain is needed.
- The server applies its own limit too, above what the gateway lets through.

Questions and addresses are not logged.

## Daily budget

One Durable Object counts what each UTC day spends on the service. At any of these limits the gateway answers 429 until midnight UTC (19:00 in Peru); cached answers go on.

| Variable | Default | 31 days | Free each month |
| --- | --- | --- | --- |
| `DAILY_REQUESTS` | 40000 | 1.24 M | 2 M requests |
| `DAILY_SECONDS` | 5000 | 155,000 | 180,000 vCPU-seconds |
| `DAILY_MEGABYTES` | 30 | 0.93 GB | 1 GiB to North America |

The figures are for one instance with 1 vCPU and 512 MiB in a region with that free tier, which belongs to the billing account: other services on it share it. A limit that is missing or is not a positive integer closes the service instead of opening it. Requests already running when the limit is reached still finish. The budget does not cover what the Worker itself costs.

## Test

```sh
bun install
bun test
bun run typecheck
```

## Deploy

1. Create a Cloud Run service that requires authentication: first generation, 1 vCPU, 512 MiB, CPU only during requests, at most 1 instance, 30 seconds of request timeout. Create an account with `roles/run.invoker` on that service and nothing else.
2. Publish the image, with `crane` and `gcloud` installed: `PROJECT=… REGION=… REPOSITORY=… SERVICE=… scripts/publish-image.sh PROGRAM DATA_FILE`. It checks the new revision before it receives traffic, and goes back if the check after it fails.
3. In `wrangler.jsonc` replace `<BACKEND_URL>`, `<DATA_VERSION>` (the script prints it) and `<REPO_URL>`.
4. `bunx wrangler secret put GOOGLE_INVOKER_KEY`: the JSON key of that account.
5. `bun run deploy`

New data: steps 2 and 5, with the new `DATA_VERSION`. To go back, run the command the script printed and deploy a `DATA_VERSION` not used before: answers of the new data may be cached under the old one.

## Turn it off

Set `ENABLED` to `"false"` and deploy: `/mcp` answers 503 with `Retry-After` and the server goes to sleep. Requests to the Worker are still billed by its plan; to stop them, remove its route or domain.
