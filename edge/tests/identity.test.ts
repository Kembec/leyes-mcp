import { beforeAll, describe, expect, test } from "bun:test";
import { Identity, TOKEN_URL } from "../src/identity";

const AUDIENCE = "https://laws.example.run.app";
let secret: string;
let publicKey: CryptoKey;

beforeAll(async () => {
	const algorithm = { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]) };
	const pair = (await crypto.subtle.generateKey(algorithm, true, ["sign", "verify"])) as CryptoKeyPair;
	publicKey = pair.publicKey;
	const der = Buffer.from((await crypto.subtle.exportKey("pkcs8", pair.privateKey)) as ArrayBuffer).toString("base64");
	const label = ["PRIVATE", "KEY"].join(" ");
	const pem = `-----BEGIN ${label}-----\n${der.replace(/(.{64})/g, "$1\n")}\n-----END ${label}-----\n`;
	secret = JSON.stringify({ client_email: "edge@example.test", private_key: pem, private_key_id: "k1" });
});

const part = (value: object): string => Buffer.from(JSON.stringify(value)).toString("base64url");

function setup(answer?: () => Promise<Response>) {
	const clock = { now: Date.UTC(2027, 0, 1) };
	const asked: RequestInit[] = [];
	const identity = new Identity(
		secret,
		AUDIENCE,
		async (url, init) => {
			expect(url).toBe(TOKEN_URL);
			asked.push(init);
			if (answer) return answer();
			return Response.json({ id_token: `h.${part({ exp: clock.now / 1000 + 3600, n: asked.length })}.s` });
		},
		() => clock.now,
	);
	return { identity, asked, clock };
}

describe("identity", () => {
	test("signs an assertion for the service", async () => {
		const { identity, asked, clock } = setup();
		await identity.get();
		const form = new URLSearchParams(asked[0]?.body as string);
		expect(form.get("grant_type")).toBe("urn:ietf:params:oauth:grant-type:jwt-bearer");
		const [head = "", claims = "", signature = ""] = (form.get("assertion") ?? "").split(".");
		const signed = new TextEncoder().encode(`${head}.${claims}`);
		const bytes = Uint8Array.from(Buffer.from(signature, "base64url"));
		expect(await crypto.subtle.verify("RSASSA-PKCS1-v1_5", publicKey, bytes, signed)).toBe(true);
		expect(JSON.parse(Buffer.from(head, "base64url").toString())).toEqual({ alg: "RS256", typ: "JWT", kid: "k1" });
		expect(JSON.parse(Buffer.from(claims, "base64url").toString())).toEqual({
			iss: "edge@example.test",
			sub: "edge@example.test",
			aud: TOKEN_URL,
			iat: clock.now / 1000,
			exp: clock.now / 1000 + 300,
			target_audience: AUDIENCE,
		});
	});

	test("keeps the token until five minutes before it expires", async () => {
		const { identity, asked, clock } = setup();
		const first = await identity.get();
		clock.now += 54 * 60_000;
		expect(await identity.get()).toBe(first);
		clock.now += 2 * 60_000;
		expect(await identity.get()).not.toBe(first);
		expect(asked).toHaveLength(2);
	});

	test("requests at the same time share one exchange", async () => {
		const { identity, asked } = setup();
		const tokens = await Promise.all([identity.get(), identity.get(), identity.get()]);
		expect(new Set(tokens).size).toBe(1);
		expect(asked).toHaveLength(1);
	});

	test("several refusals of one token ask for one new token", async () => {
		const { identity, asked } = setup();
		const refused = await identity.get();
		const [one, two] = await Promise.all([identity.renew(refused), identity.renew(refused)]);
		expect(one).not.toBe(refused);
		expect(two).toBe(one);
		await identity.renew(refused);
		expect(asked).toHaveLength(2);
	});

	test("does not wait for an exchange that was abandoned", async () => {
		let stuck = true;
		const { identity, clock } = setup(async () =>
			stuck ? new Promise<Response>(() => {}) : Response.json({ id_token: `h.${part({ exp: 9e9 })}.s` }),
		);
		void identity.get().catch(() => {});
		stuck = false;
		clock.now += 6_000;
		expect(await identity.get()).toStartWith("h.");
	});

	test("waits for the exchange of another request with a clock of its own", async () => {
		const { identity, asked, clock } = setup();
		// What a cancelled request leaves behind: a promise that never settles, 40 ms before it is given up.
		Object.assign(identity, { pending: { token: new Promise(() => {}), since: clock.now - 4_960 } });
		expect(await identity.get()).toStartWith("h.");
		expect(asked).toHaveLength(1);
	});

	test("one that waited for an exchange that failed does its own", async () => {
		let calls = 0;
		const { identity } = setup(async () => {
			if (++calls === 1) throw new Error("cancelled");
			return Response.json({ id_token: `h.${part({ exp: 9e9 })}.s` });
		});
		const [first, second] = await Promise.allSettled([identity.get(), identity.get()]);
		expect(first.status).toBe("rejected");
		expect(second.status).toBe("fulfilled");
	});

	test("a failure carries no detail and is not kept", async () => {
		let fails = true;
		const { identity } = setup(async () =>
			fails ? new Response("secret detail", { status: 400 }) : Response.json({ id_token: `h.${part({ exp: 9e9 })}.s` }),
		);
		const failure = await identity.get().catch((error: Error) => error.message);
		expect(failure).toBe("no identity");
		fails = false;
		expect(await identity.get()).toStartWith("h.");
	});
});
