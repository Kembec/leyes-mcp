export const SECURITY_HEADERS: Record<string, string> = {
	"Access-Control-Allow-Origin": "*",
	"Cache-Control": "no-store",
	"Content-Security-Policy": "default-src 'none'",
	"Referrer-Policy": "no-referrer",
	"Strict-Transport-Security": "max-age=31536000",
	"X-Content-Type-Options": "nosniff",
};

export type RpcId = string | number;

export function reply(status: number, body: string | null, headers: Record<string, string> = {}): Response {
	return new Response(body, { status, headers: { ...SECURITY_HEADERS, ...headers } });
}

export function json(status: number, value: unknown, headers: Record<string, string> = {}): Response {
	return reply(status, JSON.stringify(value), { "Content-Type": "application/json", ...headers });
}

/** A JSON-RPC error. `message` is read by people, so it is written in Spanish. */
export function rpcError(
	status: number,
	code: number,
	message: string,
	id: RpcId | null = null,
	retryAfter?: number,
): Response {
	const headers: Record<string, string> = retryAfter ? { "Retry-After": String(retryAfter) } : {};
	return json(status, { jsonrpc: "2.0", id, error: { code, message } }, headers);
}
