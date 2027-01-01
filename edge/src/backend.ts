import type { Spent } from "./budget";
import { within } from "./deadline";
import type { Fetch, TokenSource } from "./identity";
import { reply, rpcError, type RpcId } from "./replies";

/** Room for a cold start, and under the 30 s a Worker may go on after its client leaves: what was spent is always noted. */
export const BACKEND_TIMEOUT_MS = 20_000;
/** Request timeout of the service. A call nobody waits for any more may be billed until then. */
export const SERVICE_TIMEOUT_MS = 30_000;
/** No honest answer comes near it: a reading is at most 12 KB of text, sent twice. */
export const MOST_ANSWER_CHARS = 512 * 1024;
/** Status line and headers, which are also billed. */
const HEADER_BYTES = 512;

export interface BackendAnswer {
	response: Response;
	/** Body of a 200 answer, the only one that may be cached. */
	okBody?: string;
	spent: Spent;
}

export interface BackendCall {
	origin: string;
	request: Fetch;
	identity: TokenSource;
	token: string;
	body: Uint8Array<ArrayBuffer>;
	headers: Headers;
	id: RpcId | null;
	timeoutMs: number;
}

const FORWARDED = ["Accept", "Content-Type", "MCP-Protocol-Version", "CF-Connecting-IP"];
/** Refusals of the backend that the client can act on. */
const PASSED: Record<number, string> = {
	400: "El servidor no aceptó la solicitud.",
	413: "La solicitud es demasiado grande.",
	415: "El tipo de contenido no está admitido.",
	429: "Demasiadas solicitudes. Espere un momento y vuelva a intentar.",
	503: "El servidor está ocupado. Vuelva a intentar en un momento.",
};

/** The address of the service, or nothing if it is not plain `https://host`: the token is bound to it. */
export function backendOrigin(address: string | undefined): string | undefined {
	if (!address || !URL.canParse(address)) return undefined;
	const url = new URL(address);
	return url.protocol === "https:" && url.href === `${url.origin}/` ? url.origin : undefined;
}

/** The body, or nothing when it passes the limit; what is left is not read. `onBytes` also hears of one cut short. */
async function limitedText(response: Response, onBytes: (count: number) => void): Promise<string | undefined> {
	if (!response.body) return "";
	let text = "";
	const decoder = new TextDecoder();
	const reader = (response.body as ReadableStream<Uint8Array>).getReader();
	for (;;) {
		const { done, value } = await reader.read();
		if (done) return text + decoder.decode();
		onBytes(value.byteLength);
		text += decoder.decode(value, { stream: true });
		if (text.length > MOST_ANSWER_CHARS) {
			await reader.cancel();
			return undefined;
		}
	}
}

/** Bytes that left the service. `fetch` decompresses, so the service says them; otherwise what was read counts. */
function sentBytes(response: Response, read: number): number {
	const said = response.headers.get("X-Body-Bytes");
	return HEADER_BYTES + (said && /^\d{1,9}$/.test(said) ? Number(said) : read);
}

function answerOf(response: Response, text: string | undefined, id: RpcId | null): Omit<BackendAnswer, "spent"> {
	if (text === undefined) return { response: rpcError(502, -32603, "La respuesta es demasiado grande.", id) };
	if (response.status === 200) {
		return { response: reply(200, text, { "Content-Type": "application/json" }), okBody: text };
	}
	if (response.status === 202) return { response: reply(202, null) };
	const message = PASSED[response.status];
	if (!message) return { response: rpcError(502, -32603, "El servidor no pudo responder.", id) };
	const wait = Number(response.headers.get("Retry-After")) || undefined;
	return { response: rpcError(response.status, -32000, message, id, wait) };
}

/** Never rejects: a failed call also spends. */
export async function callBackend(call: BackendCall): Promise<BackendAnswer> {
	const headers = new Headers();
	for (const name of FORWARDED) {
		const value = call.headers.get(name);
		if (value) headers.set(name, value);
	}
	const abort = new AbortController();
	const ask = (token: string): Promise<Response> => {
		headers.set("Authorization", `Bearer ${token}`);
		const { body } = call;
		return call.request(`${call.origin}/mcp`, { method: "POST", headers, body, signal: abort.signal, redirect: "manual" });
	};
	const began = Date.now();
	let read = 0;
	let answered: Response | undefined;
	const bytes = (): number => (answered ? sentBytes(answered, read) : HEADER_BYTES);
	const exchange = async (): Promise<BackendAnswer> => {
		let response = await ask(call.token);
		// What IAM refuses is not billed, so the second attempt goes on the same reservation.
		if (response.status === 401 || response.status === 403) {
			await response.body?.cancel();
			response = await ask(await call.identity.renew(call.token));
		}
		answered = response;
		const text = await limitedText(response, (count) => void (read += count));
		const spent = { millis: Date.now() - began, bytes: bytes() };
		return { ...answerOf(response, text, call.id), spent };
	};
	try {
		return await within(call.timeoutMs, exchange(), () => abort.abort());
	} catch {
		if (abort.signal.aborted) {
			const response = rpcError(504, -32603, "El servidor tardó demasiado en responder.", call.id);
			return { response, spent: { millis: SERVICE_TIMEOUT_MS, bytes: bytes() } };
		}
		const response = rpcError(502, -32603, "No se pudo contactar al servidor.", call.id);
		return { response, spent: { millis: Date.now() - began, bytes: bytes() } };
	}
}
