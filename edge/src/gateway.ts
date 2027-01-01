import { BACKEND_TIMEOUT_MS, backendOrigin, callBackend } from "./backend";
import { dailyLimits, type Budget, type BudgetSettings, type Spent } from "./budget";
import { clientKey } from "./client-key";
import { within } from "./deadline";
import type { Fetch, TokenSource } from "./identity";
import { json, reply, rpcError, type RpcId } from "./replies";
import { parseMessage, readBody, type RpcMessage } from "./request";
import { cacheableResult, cacheKey, storable, type ResultStore } from "./result-cache";

/** Extra tokens a `tools/call` costs on top of the one every POST costs. */
export const TOOL_CALL_EXTRA = 2;

export interface RateLimiter {
	limit(options: { key: string; delta?: number }): Promise<{ success: boolean }>;
}

/** An account of the day that does not answer in this time counts as a refusal. */
const BUDGET_TIMEOUT_MS = 3_000;

export interface GatewaySettings extends BudgetSettings {
	ENABLED?: string;
	/** `https://host` of the private service. */
	BACKEND_URL?: string;
	DATA_VERSION: string;
	REPO_URL: string;
	CLIENT_LIMIT: RateLimiter;
	GLOBAL_LIMIT: RateLimiter;
}

export interface Dependencies {
	request: Fetch;
	/** Nothing without the secret: no call could be answered. */
	identity: TokenSource | undefined;
	budget: Budget;
	store: ResultStore;
	defer(work: Promise<unknown>): void;
	timeoutMs?: number;
}

const disabled = (): Response =>
	rpcError(503, -32000, "El servicio está apagado por ahora. Vuelva a intentar más tarde.", null, 3600);

const tooMany = (id: RpcId | null = null): Response =>
	rpcError(429, -32000, "Demasiadas solicitudes. Espere un minuto y vuelva a intentar.", id, 60);

const unavailable = (id: RpcId | null): Response =>
	rpcError(503, -32000, "El servicio no está disponible. Vuelva a intentar más tarde.", id, 3600);

const spentDay = (id: RpcId | null, retryAfter: number): Response => {
	const message =
		"El servicio llegó a su límite de consultas de hoy. Vuelva a intentar después de las 7 de la noche, hora de Perú.";
	return rpcError(429, -32000, message, id, retryAfter);
};

/** A second attempt covers a passing failure. Counting twice would only close the day sooner. */
async function settle(budget: Budget, spent: Spent): Promise<void> {
	try {
		await budget.settle(spent);
	} catch {
		await budget.settle(spent);
	}
}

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
	// The server keeps no sessions, so notifications and pings need no server.
	if (message.id === undefined) return reply(202, null);
	if (message.method === "ping") return json(200, { jsonrpc: "2.0", id: message.id, result: {} });
	if (!(await settings.GLOBAL_LIMIT.limit({ key: "global" })).success) return tooMany(id);
	// A version left as in the template would mix the answers of different data.
	if (!/^[\w.-]+$/.test(settings.DATA_VERSION ?? "")) return unavailable(id);
	const cached = await cacheKey(message, settings.DATA_VERSION);
	if (cached) {
		const hit = await deps.store.match(cached);
		if (hit) return json(200, { jsonrpc: "2.0", id: message.id, result: await hit.json() });
	}
	const origin = backendOrigin(settings.BACKEND_URL);
	const limits = dailyLimits(settings);
	const { identity, budget } = deps;
	if (!origin || !limits || !identity) return unavailable(id);
	let token: string;
	try {
		token = await identity.get();
		// Nothing is sent unless the day has room, and an account that fails has none.
		const grant = await within(BUDGET_TIMEOUT_MS, budget.take(limits));
		if (!grant.granted) return spentDay(id, grant.retryAfter);
	} catch {
		return unavailable(id);
	}
	const call = callBackend({
		origin,
		request: deps.request,
		identity,
		token,
		body,
		headers: request.headers,
		id,
		timeoutMs: deps.timeoutMs ?? BACKEND_TIMEOUT_MS,
	});
	// Registered before the wait: a client that leaves must not hide what it spent.
	deps.defer(call.then(({ spent }) => settle(budget, spent)));
	const { response, okBody } = await call;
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
	// Answered at the edge: a health probe must not wake the server or spend the day.
	if (path === "/healthz") return json(200, { status: "ok" });
	try {
		return await post(request, settings, deps);
	} catch {
		return rpcError(500, -32603, "Error interno.");
	}
}
