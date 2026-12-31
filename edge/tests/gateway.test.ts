import { describe, expect, test } from "bun:test";
import { clientKey } from "../src/client-key";
import { handle, type Dependencies, type GatewaySettings } from "../src/gateway";

function setup(options: { backend?: (r: Request) => Promise<Response>; client?: number; global?: number } = {}) {
	const spent = { client: [] as number[], global: 0, backend: [] as Request[] };
	const saved = new Map<string, Response>();
	let clientLeft = options.client ?? 60;
	let globalLeft = options.global ?? 1200;
	const settings: GatewaySettings = {
		EDGE_KEY: "test-key",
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
		backend: (r) => {
			spent.backend.push(r);
			return backend(r);
		},
		store: {
			match: async (key) => saved.get(key)?.clone(),
			put: async (key, response) => void saved.set(key, response),
		},
		defer: () => {},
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
	return { send, other, spent, saved, settings };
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
	test("a large body spends no token and never reaches the container", async () => {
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

describe("container", () => {
	test("forwards the key and the address, not the origin", async () => {
		const { send, spent } = setup();
		await send(call(1), { Origin: "https://app.example" });
		const headers = spent.backend[0]?.headers;
		expect(headers?.get("X-Edge-Key")).toBe("test-key");
		expect(headers?.get("CF-Connecting-IP")).toBe("203.0.113.7");
		expect(headers?.get("Origin")).toBeNull();
	});

	test("sends nothing without the secret", async () => {
		const { send, settings, spent } = setup();
		delete settings.EDGE_KEY;
		expect((await send(call(1))).status).toBe(503);
		expect(spent.backend).toHaveLength(0);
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
