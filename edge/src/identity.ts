import { within } from "./deadline";

/** The identity the private service accepts: a Google ID token of an account that may only invoke it. */
export const TOKEN_URL = "https://oauth2.googleapis.com/token";
const TOKEN_TIMEOUT_MS = 5_000;
const RENEW_BEFORE_MS = 5 * 60_000;
const GRANT = "urn:ietf:params:oauth:grant-type:jwt-bearer";

export type Fetch = (url: string, init: RequestInit) => Promise<Response>;

export interface TokenSource {
	get(): Promise<string>;
	/** A token other than the one the service refused. */
	renew(refused: string): Promise<string>;
}

interface AccountKey {
	client_email: string;
	private_key: string;
	private_key_id: string;
}

const base64url = (bytes: Uint8Array): string =>
	btoa(String.fromCharCode(...bytes)).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
const encoded = (value: unknown): string => base64url(new TextEncoder().encode(JSON.stringify(value)));

async function signedAssertion(key: AccountKey, audience: string, now: number): Promise<string> {
	const pem = key.private_key.replace(/-----[A-Z ]+-----|\s/g, "");
	const der = Uint8Array.from(atob(pem), (c) => c.charCodeAt(0));
	const algorithm = { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" };
	const signer = await crypto.subtle.importKey("pkcs8", der, algorithm, false, ["sign"]);
	const issued = Math.floor(now / 1000);
	const head = encoded({ alg: "RS256", typ: "JWT", kid: key.private_key_id });
	const claims = encoded({
		iss: key.client_email,
		sub: key.client_email,
		aud: TOKEN_URL,
		iat: issued,
		exp: issued + 300,
		target_audience: audience,
	});
	const signature = await crypto.subtle.sign(algorithm.name, signer, new TextEncoder().encode(`${head}.${claims}`));
	return `${head}.${claims}.${base64url(new Uint8Array(signature))}`;
}

function expiry(token: string): number {
	const claims = token.split(".")[1]?.replaceAll("-", "+").replaceAll("_", "/") ?? "";
	const { exp } = JSON.parse(atob(claims)) as { exp?: unknown };
	if (typeof exp !== "number") throw new Error("no expiry");
	return exp * 1000;
}

export class Identity implements TokenSource {
	private current: { token: string; until: number } | undefined;
	private pending: { token: Promise<string>; since: number } | undefined;

	constructor(
		private readonly secret: string,
		private readonly audience: string,
		private readonly request: Fetch,
		private readonly now: () => number = Date.now,
	) {}

	async get(): Promise<string> {
		const time = this.now();
		if (this.current && time < this.current.until - RENEW_BEFORE_MS) return this.current.token;
		// The runtime may cancel the request that began an exchange, and then its promise never settles or rejects at once:
		// it is waited for with a clock of this request, and then tried again here.
		const left = this.pending ? this.pending.since + TOKEN_TIMEOUT_MS - time : 0;
		if (this.pending && left > 0) {
			try {
				return await within(left, this.pending.token);
			} catch {
				// Goes on with an exchange of its own.
			}
		}
		const pending = { token: within(TOKEN_TIMEOUT_MS, this.exchange(time)), since: time };
		this.pending = pending;
		try {
			return await pending.token;
		} finally {
			if (this.pending === pending) this.pending = undefined;
		}
	}

	renew(refused: string): Promise<string> {
		// Several refusals at once ask for one new token.
		if (this.current?.token === refused) this.current = undefined;
		return this.get();
	}

	/** Errors carry no detail: Google's answer may quote the assertion. */
	private async exchange(time: number): Promise<string> {
		const assertion = await signedAssertion(JSON.parse(this.secret) as AccountKey, this.audience, time);
		const response = await this.request(TOKEN_URL, {
			method: "POST",
			headers: { "Content-Type": "application/x-www-form-urlencoded" },
			body: new URLSearchParams({ grant_type: GRANT, assertion }).toString(),
			redirect: "manual",
		});
		if (response.status !== 200) throw new Error("no identity");
		const { id_token: token } = (await response.json()) as { id_token?: unknown };
		if (typeof token !== "string") throw new Error("no identity");
		this.current = { token, until: expiry(token) };
		return token;
	}
}
