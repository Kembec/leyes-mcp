import { describe, expect, test } from "bun:test";
import { backendOrigin } from "../src/backend";
import type { Grant, Spent } from "../src/budget";
import { clientKey } from "../src/client-key";
import { handle, type Dependencies, type GatewaySettings } from "../src/gateway";

interface Options {
	backend?: (r: Request) => Promise<Response>;
	client?: number;
	global?: number;
	take?: () => Promise<Grant>;
	settle?: (spent: Spent) => Promise<void>;
	token?: () => Promise<string>;
}

function setup(options: Options = {}) {
	const spent = { client: [] as number[], global: 0, backend: [] as Request[] };
	const day = { taken: 0, settled: [] as Spent[], renewed: [] as string[] };
	const deferred: Promise<unknown>[] = [];
	const saved = new Map<string, Response>();
	let clientLeft = options.client ?? 60;
	let globalLeft = options.global ?? 1200;
	const settings: GatewaySettings = {
		BACKEND_URL: "https://laws.example.run.app",
		DAILY_REQUESTS: "10",
		DAILY_SECONDS: "10",
		DAILY_MEGABYTES: "1",
		DATA_VERSION: "1",
		REPO_URL: "https://example.org/repo",
		CLIENT_LIMIT: {
			async limit({ delta = 1 }) {
				spent.client.push(delta);
				clientLeft -= delta;
				return { success: clientLeft >= 0 };
			},
		},
		GLOBAL_LIMIT: {
			async limit() {
				spent.global++;
				return { success: --globalLeft >= 0 };
			},
		},
	};
	const backend =
		options.backend ??
		(async () => Response.json({ jsonrpc: "2.0", id: 1, result: { content: [{ type: "text", text: "ley" }] } }));
	const deps: Dependencies = {
		request: (url, init) => {
			const r = new Request(url, init);
			spent.backend.push(r);
			return backend(r);
		},
		identity: {
			get: options.token ?? (async () => "token-1"),
			renew: async (refused) => {
				day.renewed.push(refused);
				return "token-2";
			},
		},
		budget: {
			take: async () => {
				day.taken++;
				return options.take ? options.take() : { granted: true };
			},
			settle: async (amount) => {
				if (options.settle) await options.settle(amount);
				day.settled.push(amount);
			},
		},
		store: {
			match: async (key) => saved.get(key)?.clone(),
			put: async (key, response) => void saved.set(key, response),
		},
		defer: (work) => void deferred.push(work),
		timeoutMs: 20,
	};
	const send = (body: unknown, headers: Record<string, string> = {}) =>
		handle(
			new Request("https://edge.test/mcp", {
				method: "POST",
				headers: { "Content-Type": "application/json", "CF-Connecting-IP": "203.0.113.7", ...headers },
				body: typeof body === "string" ? body : JSON.stringify(body),
			}),
			settings,
			deps,
		);
	const other = (method: string, path: string) =>
		handle(new Request(`https://edge.test${path}`, { method }), settings, deps);
	return { send, other, spent, saved, settings, deps, day, deferred };
}

const call = (id: string | number, args: object = { a: 1, b: 2 }) => ({
	jsonrpc: "2.0",
	id,
	method: "tools/call",
	params: { name: "search", arguments: args },
});

describe("routes", () => {
	test("answers each route and method", async () => {
		const { other, spent } = setup();
		expect(await (await other("GET", "/")).text()).toContain("https://example.org/repo");
		expect((await other("GET", "/healthz")).status).toBe(200);
		expect((await other("OPTIONS", "/mcp")).headers.get("Access-Control-Allow-Origin")).toBe("*");
		expect((await other("GET", "/mcp")).status).toBe(405);
		expect((await other("POST", "/healthz")).status).toBe(405);
		expect((await other("GET", "/nothing")).status).toBe(404);
		expect((await other("GET", "/constructor")).status).toBe(404);
		expect(spent.backend).toHaveLength(0);
	});
});

describe("filters", () => {
	test("a large body spends no token and never reaches the server", async () => {
		const { send, spent } = setup();
		expect((await send("x".repeat(32 * 1024 + 1), { "Content-Type": "text/plain" })).status).toBe(413);
		expect((await send("{}", { "Content-Length": "999999" })).status).toBe(413);
		expect(spent).toEqual({ client: [], global: 0, backend: [] });
	});

	test("content type is checked before the rate limit", async () => {
		const { send, spent } = setup();
		expect((await send(call(1), { "Content-Type": "text/plain" })).status).toBe(415);
		expect(spent.client).toEqual([]);
	});

	test("rejects batches, bad JSON and bad messages before the global limit", async () => {
		const { send, spent } = setup();
		for (const body of [[call(1)], "{", { jsonrpc: "1.0", id: 1, method: "x" }, { jsonrpc: "2.0", id: null, method: "x" }]) {
			expect((await send(body)).status).toBe(400);
		}
		expect(spent.global).toBe(0);
		expect(spent.backend).toHaveLength(0);
	});

	test("a tool call costs more than a list", async () => {
		const { send, spent } = setup();
		await send({ jsonrpc: "2.0", id: 1, method: "tools/list" });
		await send(call(2));
		expect(spent.client).toEqual([1, 1, 2]);
	});

	test("limits by client and globally, with Retry-After and a message", async () => {
		for (const limits of [{ client: 0 }, { client: 1 }, { global: 0 }]) {
			const { send, spent } = setup(limits);
			const response = await send(call(1));
			expect(response.status).toBe(429);
			expect(response.headers.get("Retry-After")).toBe("60");
			expect(await response.text()).toContain("Demasiadas solicitudes");
			expect(spent.backend).toHaveLength(0);
		}
	});

	test("groups IPv6 clients by /64", () => {
		expect(clientKey("2001:db8:0:1::5")).toBe(clientKey("2001:0db8:0000:0001:ffff:ffff:ffff:ffff"));
		expect(clientKey("2001:db8:0:2::5")).not.toBe(clientKey("2001:db8:0:1::5"));
		expect(clientKey("::ffff:203.0.113.7")).toBe("203.0.113.7");
	});

	test("answers ping and notifications at the edge", async () => {
		const { send, spent } = setup();
		expect(await (await send({ jsonrpc: "2.0", id: "p", method: "ping" })).json()).toEqual({
			jsonrpc: "2.0",
			id: "p",
			result: {},
		});
		expect((await send({ jsonrpc: "2.0", method: "notifications/initialized" })).status).toBe(202);
		expect(spent.backend).toHaveLength(0);
	});

	test("the switch turns the service off", async () => {
		const { send, other, settings, spent } = setup();
		settings.ENABLED = "false";
		const response = await send(call(1));
		expect(response.status).toBe(503);
		expect(response.headers.get("Retry-After")).toBe("3600");
		expect((await other("GET", "/healthz")).status).toBe(503);
		expect(spent).toEqual({ client: [], global: 0, backend: [] });
	});
});

describe("server", () => {
	test("calls the private service with its token, not with the origin", async () => {
		const { send, spent } = setup();
		await send(call(1), { Origin: "https://app.example", Authorization: "Bearer of-the-client" });
		expect(spent.backend[0]?.url).toBe("https://laws.example.run.app/mcp");
		const headers = spent.backend[0]?.headers;
		expect(headers?.get("Authorization")).toBe("Bearer token-1");
		expect(headers?.get("CF-Connecting-IP")).toBe("203.0.113.7");
		expect(headers?.get("Origin")).toBeNull();
	});

	test("accepts only a plain https address", () => {
		expect(backendOrigin("https://laws.example.run.app/")).toBe("https://laws.example.run.app");
		for (const bad of [undefined, "", "<BACKEND_URL>", "http://a.test", "https://a.test/mcp", "https://u:p@a.test", "https://a.test/?q"]) {
			expect(backendOrigin(bad)).toBeUndefined();
		}
	});

	test("sends nothing without the secret, the address or an identity", async () => {
		const noSecret = setup();
		noSecret.deps.identity = undefined;
		const noAddress = setup();
		delete noAddress.settings.BACKEND_URL;
		const noIdentity = setup({ token: () => Promise.reject(new Error("secret detail")) });
		for (const { send, spent, day } of [noSecret, noAddress, noIdentity]) {
			const response = await send(call(1));
			expect(response.status).toBe(503);
			expect(await response.text()).not.toContain("secret detail");
			expect(spent.backend).toHaveLength(0);
			expect(day.taken).toBe(0);
		}
	});

	test("renews a refused token once", async () => {
		for (const status of [401, 403]) {
			const { send, spent, day } = setup({ backend: async () => new Response("secret detail", { status }) });
			const response = await send(call(1));
			expect(response.status).toBe(502);
			expect(await response.text()).not.toContain("secret detail");
			expect(day.renewed).toEqual(["token-1"]);
			expect(spent.backend.map((r) => r.headers.get("Authorization"))).toEqual(["Bearer token-1", "Bearer token-2"]);
			expect(day.taken).toBe(1);
		}
	});

	test("drops an answer that is too large", async () => {
		const { send, saved } = setup({ backend: async () => new Response("x".repeat(600 * 1024)) });
		const response = await send(call(1));
		expect(response.status).toBe(502);
		expect((await response.text()).length).toBeLessThan(500);
		expect(saved.size).toBe(0);
	});

	test("turns failures into clean JSON-RPC errors", async () => {
		const cases: [() => Promise<Response>, number][] = [
			[() => Promise.reject(new Error("secret detail")), 502],
			[async () => new Response("secret detail", { status: 500 }), 502],
			[() => new Promise<Response>(() => {}), 504],
		];
		for (const [backend, status] of cases) {
			const response = await setup({ backend }).send(call(9));
			expect(response.status).toBe(status);
			const text = await response.text();
			expect(JSON.parse(text).id).toBe(9);
			expect(text).not.toContain("secret detail");
		}
	});
});

describe("daily budget", () => {
	test("a closed day answers 429 until it opens, and cached answers go on", async () => {
		let open = true;
		const take = async (): Promise<Grant> => (open ? { granted: true } : { granted: false, retryAfter: 1234 });
		const { send, spent } = setup({ take });
		await send(call(1));
		open = false;
		const response = await send(call(2, { other: true }));
		expect(response.status).toBe(429);
		expect(response.headers.get("Retry-After")).toBe("1234");
		expect(await response.text()).toContain("límite de consultas de hoy");
		expect((await send(call(3))).status).toBe(200);
		expect(spent.backend).toHaveLength(1);
	});

	test("without a valid limit or an account that answers, nothing is sent", async () => {
		const typo = setup();
		typo.settings.DAILY_SECONDS = "5,000";
		const broken = setup({ take: () => Promise.reject(new Error("down")) });
		for (const { send, spent } of [typo, broken]) {
			expect((await send(call(1))).status).toBe(503);
			expect(spent.backend).toHaveLength(0);
		}
	});

	test("counts the bytes the service says it sent, or the ones read", async () => {
		const text = JSON.stringify({ jsonrpc: "2.0", id: 1, result: {} });
		for (const [headers, bytes] of [[{ "X-Body-Bytes": "7" }, 7], [{}, text.length], [{ "X-Body-Bytes": "-1" }, text.length]] as const) {
			const { send, day, deferred } = setup({ backend: async () => new Response(text, { headers }) });
			const response = await send(call(1));
			expect(response.headers.get("X-Body-Bytes")).toBeNull();
			await Promise.all(deferred);
			expect(day.settled.map((s) => s.bytes)).toEqual([bytes + 512]);
		}
	});

	test("a call without an answer is charged until the service gives up", async () => {
		const { send, day, deferred } = setup({ backend: () => new Promise<Response>(() => {}) });
		expect((await send(call(1))).status).toBe(504);
		await Promise.all(deferred);
		expect(day.settled).toEqual([{ millis: 30_000, bytes: 512 }]);
	});

	test("an answer cut short counts what the service says it sent, or what arrived", async () => {
		for (const [headers, bytes] of [[{}, 100], [{ "X-Body-Bytes": "900" }, 900]] as const) {
			let pulls = 0;
			const body = new ReadableStream({
				pull(controller) {
					if (pulls++ === 0) controller.enqueue(new Uint8Array(100));
					else controller.error(new Error("cut"));
				},
			});
			const { send, day, deferred } = setup({ backend: async () => new Response(body, { headers }) });
			expect((await send(call(1))).status).toBe(502);
			await Promise.all(deferred);
			expect(day.settled.map((s) => s.bytes)).toEqual([bytes + 512]);
		}
	});

	test("tries twice to note what was spent", async () => {
		let failures = 1;
		const settle = async () => {
			if (failures-- > 0) throw new Error("passing");
		};
		const { send, day, deferred } = setup({ settle });
		await send(call(1));
		await Promise.all(deferred);
		expect(day.settled).toHaveLength(1);
	});
});

describe("cache", () => {
	test("hits with another id and another key order", async () => {
		const { send, spent } = setup();
		await send(call(1));
		const response = await send(call("two", { b: 2, a: 1 }));
		expect(await response.json()).toEqual({
			jsonrpc: "2.0",
			id: "two",
			result: { content: [{ type: "text", text: "ley" }] },
		});
		expect(spent.backend).toHaveLength(1);
	});

	test("a connection does not wake the server twice", async () => {
		const { send, spent } = setup();
		const initialize = (id: number, protocolVersion: string, name: string) => ({
			jsonrpc: "2.0",
			id,
			method: "initialize",
			params: { protocolVersion, clientInfo: { name } },
		});
		await send(initialize(1, "2025-06-18", "one"));
		await send({ jsonrpc: "2.0", id: 2, method: "tools/list" });
		expect(spent.backend).toHaveLength(2);
		expect(((await (await send(initialize(3, "2025-06-18", "two"))).json()) as { id: number }).id).toBe(3);
		await send({ jsonrpc: "2.0", id: 4, method: "tools/list", params: {} });
		expect(spent.backend).toHaveLength(2);
		await send(initialize(5, "2025-03-26", "one"));
		expect(spent.backend).toHaveLength(3);
	});

	test("a version left as in the template closes the service", async () => {
		for (const version of ["<DATA_VERSION>", "", undefined]) {
			const { send, settings, spent } = setup();
			Object.assign(settings, { DATA_VERSION: version });
			expect((await send(call(1))).status).toBe(503);
			expect(spent.backend).toHaveLength(0);
		}
	});

	test("a new data version misses", async () => {
		const { send, settings, spent } = setup();
		await send(call(1));
		settings.DATA_VERSION = "2";
		await send(call(1));
		expect(spent.backend).toHaveLength(2);
	});

	test("never keeps errors", async () => {
		for (const body of [{ error: { code: -1, message: "no" } }, { result: { isError: true } }]) {
			const { send, saved, spent } = setup({ backend: async () => Response.json({ jsonrpc: "2.0", id: 1, ...body }) });
			await send(call(1));
			await send(call(1));
			expect(saved.size).toBe(0);
			expect(spent.backend).toHaveLength(2);
		}
	});
});
