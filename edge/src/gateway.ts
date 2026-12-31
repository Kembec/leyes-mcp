import { BACKEND_TIMEOUT_MS, callBackend, type Backend } from "./backend";
import { clientKey } from "./client-key";
import { json, reply, rpcError, type RpcId } from "./replies";
import { parseMessage, readBody, type RpcMessage } from "./request";
import { cacheableResult, cacheKey, storable, type ResultStore } from "./result-cache";

/** Extra tokens a `tools/call` costs on top of the one every POST costs. */
export const TOOL_CALL_EXTRA = 2;

export interface RateLimiter {
	limit(options: { key: string; delta?: number }): Promise<{ success: boolean }>;
}

export interface GatewaySettings {
	ENABLED?: string;
	EDGE_KEY?: string;
	DATA_VERSION: string;
	REPO_URL: string;
	CLIENT_LIMIT: RateLimiter;
	GLOBAL_LIMIT: RateLimiter;
}

export interface Dependencies {
	backend: Backend;
	store: ResultStore;
	defer(work: Promise<unknown>): void;
	timeoutMs?: number;
}

const disabled = (): Response =>
	rpcError(503, -32000, "El servicio está apagado por ahora. Vuelva a intentar más tarde.", null, 3600);

const tooMany = (id: RpcId | null = null): Response =>
	rpcError(429, -32000, "Demasiadas solicitudes. Espere un minuto y vuelva a intentar.", id, 60);

async function post(request: Request, settings: GatewaySettings, deps: Dependencies): Promise<Response> {
	const body = await readBody(request);
	if (!body) return rpcError(413, -32600, "La solicitud supera el máximo de 32 KiB.");
	const media = request.headers.get("Content-Type")?.split(";")[0]?.trim().toLowerCase();
	if (media !== "application/json") return rpcError(415, -32600, "Use Content-Type: application/json.");
	const key = clientKey(request.headers.get("CF-Connecting-IP"));
	if (!(await settings.CLIENT_LIMIT.limit({ key })).success) return tooMany();
	const parsed = parseMessage(body);
	if (!("message" in parsed)) return rpcError(400, parsed.code, parsed.reason);
	return answer(request, body, parsed.message, key, settings, deps);
}

async function answer(
	request: Request,
	body: Uint8Array<ArrayBuffer>,
	message: RpcMessage,
	key: string,
	settings: GatewaySettings,
	deps: Dependencies,
): Promise<Response> {
	const id = message.id ?? null;
	if (message.method === "tools/call") {
		if (!(await settings.CLIENT_LIMIT.limit({ key, delta: TOOL_CALL_EXTRA })).success) return tooMany(id);
	}
	// The server keeps no sessions, so notifications and pings need no container.
	if (message.id === undefined) return reply(202, null);
	if (message.method === "ping") return json(200, { jsonrpc: "2.0", id: message.id, result: {} });
	if (!(await settings.GLOBAL_LIMIT.limit({ key: "global" })).success) return tooMany(id);
	const cached = await cacheKey(message, settings.DATA_VERSION);
	if (cached) {
		const hit = await deps.store.match(cached);
		if (hit) return json(200, { jsonrpc: "2.0", id: message.id, result: await hit.json() });
	}
	// Without the secret the backend would be open, so nothing is sent.
	if (!settings.EDGE_KEY) return rpcError(503, -32000, "El servicio no está disponible.", id, 3600);
	const { response, okBody } = await callBackend({
		backend: deps.backend,
		body,
		headers: request.headers,
		edgeKey: settings.EDGE_KEY,
		id,
		timeoutMs: deps.timeoutMs ?? BACKEND_TIMEOUT_MS,
	});
	const result = cached && okBody !== undefined ? cacheableResult(okBody) : undefined;
	if (cached && result !== undefined) deps.defer(deps.store.put(cached, storable(result)));
	return response;
}

const METHODS: Record<string, string[]> = {
	"/": ["GET"],
	"/healthz": ["GET"],
	"/mcp": ["POST", "OPTIONS"],
};

export async function handle(request: Request, settings: GatewaySettings, deps: Dependencies): Promise<Response> {
	const path = new URL(request.url).pathname;
	const allowed = Object.hasOwn(METHODS, path) ? METHODS[path] : undefined;
	if (!allowed) return reply(404, null);
	if (!allowed.includes(request.method)) return reply(405, null, { Allow: allowed.join(", ") });
	if (path === "/") {
		const text = `Servidor MCP de leyes peruanas. El punto de conexión es POST /mcp.\n${settings.REPO_URL}\n`;
		return reply(200, text, { "Content-Type": "text/plain; charset=utf-8" });
	}
	if (request.method === "OPTIONS") {
		return reply(204, null, {
			"Access-Control-Allow-Methods": "POST, OPTIONS",
			"Access-Control-Allow-Headers": "Content-Type, Accept, MCP-Protocol-Version",
			"Access-Control-Max-Age": "86400",
		});
	}
	if (settings.ENABLED === "false") return disabled();
	// Answered at the edge: a health probe must not wake the container or keep it awake.
	if (path === "/healthz") return json(200, { status: "ok" });
	try {
		return await post(request, settings, deps);
	} catch {
		return rpcError(500, -32603, "Error interno.");
	}
}
