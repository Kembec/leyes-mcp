import type { RpcId } from "./replies";

export const MAX_BODY_BYTES = 32 * 1024;

/** The body, or null when it is larger than the limit, whatever `Content-Length` claimed. */
export async function readBody(request: Request): Promise<Uint8Array<ArrayBuffer> | null> {
	if (Number(request.headers.get("Content-Length") ?? 0) > MAX_BODY_BYTES) return null;
	const reader = (request.body as ReadableStream<Uint8Array> | null)?.getReader();
	if (!reader) return new Uint8Array();
	const chunks: Uint8Array[] = [];
	let size = 0;
	for (;;) {
		const { done, value } = await reader.read();
		if (done) break;
		size += value.byteLength;
		if (size > MAX_BODY_BYTES) {
			await reader.cancel();
			return null;
		}
		chunks.push(value);
	}
	const body = new Uint8Array(size);
	let offset = 0;
	for (const chunk of chunks) {
		body.set(chunk, offset);
		offset += chunk.byteLength;
	}
	return body;
}

export interface RpcMessage {
	/** Absent for notifications. */
	id?: RpcId;
	method: string;
	params?: Record<string, unknown>;
}

export type Parsed = { message: RpcMessage } | { code: number; reason: string };

export function isObject(value: unknown): value is Record<string, unknown> {
	return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function parseMessage(body: Uint8Array): Parsed {
	let value: unknown;
	try {
		value = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(body));
	} catch {
		return { code: -32700, reason: "El mensaje no es JSON válido." };
	}
	if (Array.isArray(value)) return { code: -32600, reason: "No se aceptan lotes: envíe un mensaje por solicitud." };
	const invalid = { code: -32600, reason: "El mensaje no es una solicitud JSON-RPC 2.0 válida." };
	if (!isObject(value) || value.jsonrpc !== "2.0" || typeof value.method !== "string") return invalid;
	const { id, method, params } = value;
	// A number outside the safe range could not be echoed back unchanged.
	const validId = typeof id === "string" || (typeof id === "number" && (!Number.isInteger(id) || Number.isSafeInteger(id)));
	if (id !== undefined && !validId) return invalid;
	return {
		message: {
			method,
			...(id !== undefined ? { id: id as RpcId } : {}),
			...(isObject(params) ? { params } : {}),
		},
	};
}
