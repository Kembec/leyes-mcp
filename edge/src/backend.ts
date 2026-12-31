import { reply, rpcError, type RpcId } from "./replies";

export const BACKEND_TIMEOUT_MS = 10_000;
/** No honest answer comes near it: a reading is at most 12 KB of text, sent twice. */
export const MOST_ANSWER_CHARS = 512 * 1024;

export type Backend = (request: Request) => Promise<Response>;

export interface BackendAnswer {
	response: Response;
	/** Body of a 200 answer, the only one that may be cached. */
	okBody?: string;
}

export interface BackendCall {
	backend: Backend;
	body: Uint8Array<ArrayBuffer>;
	headers: Headers;
	edgeKey: string;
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

/** The body, or nothing when it passes the limit; what is left is not read. */
async function limitedText(response: Response): Promise<string | undefined> {
	if (!response.body) return "";
	let text = "";
	const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
	for (;;) {
		const { done, value } = await reader.read();
		if (done) return text;
		text += value;
		if (text.length > MOST_ANSWER_CHARS) {
			await reader.cancel();
			return undefined;
		}
	}
}

export async function callBackend(call: BackendCall): Promise<BackendAnswer> {
	const headers = new Headers({ "X-Edge-Key": call.edgeKey });
	for (const name of FORWARDED) {
		const value = call.headers.get(name);
		if (value) headers.set(name, value);
	}
	const abort = new AbortController();
	let timer: ReturnType<typeof setTimeout> | undefined;
	// The race also covers a backend that ignores the signal, such as a container that is still starting.
	const deadline = new Promise<never>((_, reject) => {
		timer = setTimeout(() => {
			abort.abort();
			reject(new Error("timeout"));
		}, call.timeoutMs);
	});
	const exchange = async (): Promise<BackendAnswer> => {
		const response = await call.backend(
			new Request("http://container/mcp", { method: "POST", headers, body: call.body, signal: abort.signal }),
		);
		const text = await limitedText(response);
		if (text === undefined) return { response: rpcError(502, -32603, "La respuesta es demasiado grande.", call.id) };
		const type = { "Content-Type": "application/json" };
		if (response.status === 200) return { response: reply(200, text, type), okBody: text };
		if (response.status === 202) return { response: reply(202, null) };
		const message = PASSED[response.status];
		if (!message) return { response: rpcError(502, -32603, "El servidor no pudo responder.", call.id) };
		const wait = Number(response.headers.get("Retry-After")) || undefined;
		return { response: rpcError(response.status, -32000, message, call.id, wait) };
	};
	try {
		return await Promise.race([exchange(), deadline]);
	} catch {
		return abort.signal.aborted
			? { response: rpcError(504, -32603, "El servidor tardó demasiado en responder.", call.id) }
			: { response: rpcError(502, -32603, "No se pudo contactar al servidor.", call.id) };
	} finally {
		clearTimeout(timer);
	}
}
