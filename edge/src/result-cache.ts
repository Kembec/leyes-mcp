import { isObject, type RpcMessage } from "./request";

export const CACHE_TTL_SECONDS = 86_400;

export interface ResultStore {
	match(key: string): Promise<Response | undefined>;
	put(key: string, response: Response): Promise<void>;
}

function canonical(value: unknown, depth = 0): string {
	if (depth > 64) throw new RangeError("too deep");
	if (Array.isArray(value)) return `[${value.map((v) => canonical(v, depth + 1)).join(",")}]`;
	if (!isObject(value)) return JSON.stringify(value);
	const entries = Object.keys(value)
		.sort()
		.map((key) => `${JSON.stringify(key)}:${canonical(value[key], depth + 1)}`);
	return `{${entries.join(",")}}`;
}

/** What the answer depends on, apart from the program and its data; nothing if the message is not cacheable. */
function question({ method, params }: RpcMessage): Record<string, unknown> | undefined {
	if (method === "tools/list") return { method };
	if (method === "initialize") {
		const version = params?.protocolVersion;
		return { method, protocolVersion: typeof version === "string" ? version : null };
	}
	if (method !== "tools/call" || typeof params?.name !== "string") return undefined;
	return { method, name: params.name, arguments: params.arguments ?? {} };
}

/** Key of an answer, or null when the message is not cacheable. `dataVersion` changes with every image. */
export async function cacheKey(message: RpcMessage, dataVersion: string): Promise<string | null> {
	const asked = question(message);
	if (!asked) return null;
	let text: string;
	try {
		text = canonical({ ...asked, dataVersion });
	} catch {
		return null;
	}
	const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
	const hex = Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, "0")).join("");
	return `https://result-cache.invalid/${hex}`;
}

/** The `result` worth keeping from a backend answer: never an error of the protocol or of the tool. */
export function cacheableResult(body: string): unknown {
	try {
		const value: unknown = JSON.parse(body);
		if (!isObject(value) || "error" in value || !isObject(value.result)) return undefined;
		return value.result.isError === true ? undefined : value.result;
	} catch {
		return undefined;
	}
}

export function storable(result: unknown): Response {
	return new Response(JSON.stringify(result), {
		headers: { "Content-Type": "application/json", "Cache-Control": `max-age=${CACHE_TTL_SECONDS}` },
	});
}
