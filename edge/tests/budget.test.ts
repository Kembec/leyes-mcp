import { Database } from "bun:sqlite";
import { describe, expect, test } from "bun:test";
import { dailyLimits, Ledger, type Sql } from "../src/budget";

const NOON = Date.UTC(2027, 0, 1, 12);
const HALF_DAY = 12 * 3600;
const limits = { requests: 3, millis: 1_000, bytes: 1_000 };

function storage(): Sql {
	const db = new Database(":memory:");
	return {
		exec(query, ...values) {
			const rows = db.query(query).all(...values) as Record<string, unknown>[];
			return { toArray: () => rows };
		},
	};
}

describe("limits", () => {
	test("reads the three settings", () => {
		expect(dailyLimits({ DAILY_REQUESTS: "40000", DAILY_SECONDS: "5000", DAILY_MEGABYTES: "30" })).toEqual({
			requests: 40_000,
			millis: 5_000_000,
			bytes: 30_000_000,
		});
	});

	test("a month at the limit stays inside the free tier", async () => {
		const text = await Bun.file(new URL("../wrangler.jsonc", import.meta.url)).text();
		const value = (name: string) => Number(new RegExp(`"${name}": "(\\d+)"`).exec(text)?.[1]);
		expect(value("DAILY_REQUESTS") * 31).toBeLessThan(2_000_000);
		expect(value("DAILY_SECONDS") * 31).toBeLessThan(180_000);
		expect(value("DAILY_MEGABYTES") * 1e6 * 31).toBeLessThan(2 ** 30);
	});

	test("anything else is no limit at all, and the caller refuses", () => {
		const good = { DAILY_REQUESTS: "1", DAILY_SECONDS: "1", DAILY_MEGABYTES: "1" };
		for (const bad of [undefined, "", "0", "-1", "1.5", "1e9", "40,000", "Infinity", "9999999999"]) {
			for (const name of Object.keys(good)) expect(dailyLimits({ ...good, [name]: bad })).toBeUndefined();
		}
	});
});

describe("ledger", () => {
	test("closes at the limit of requests until midnight UTC", () => {
		const ledger = new Ledger(storage());
		for (let i = 0; i < 3; i++) expect(ledger.take(limits, NOON)).toEqual({ granted: true });
		expect(ledger.take(limits, NOON)).toEqual({ granted: false, retryAfter: HALF_DAY });
	});

	test("closes at the limit of time, counted in steps of 100 ms", () => {
		const ledger = new Ledger(storage());
		ledger.take(limits, NOON);
		ledger.settle({ millis: 801, bytes: 0 }, NOON);
		expect(ledger.take(limits, NOON).granted).toBe(true);
		expect(ledger.take(limits, NOON).granted).toBe(false);
	});

	test("closes at the limit of bytes", () => {
		const ledger = new Ledger(storage());
		ledger.take(limits, NOON);
		ledger.settle({ millis: 5, bytes: 999 }, NOON);
		expect(ledger.take(limits, NOON).granted).toBe(true);
		ledger.settle({ millis: 5, bytes: 1 }, NOON);
		expect(ledger.take(limits, NOON).granted).toBe(false);
	});

	test("a new day opens it, and a clock that goes back does not", () => {
		const ledger = new Ledger(storage());
		const next = NOON + HALF_DAY * 1000;
		ledger.settle({ millis: 5_000, bytes: 0 }, NOON);
		expect(ledger.take(limits, next - 1)).toEqual({ granted: false, retryAfter: 1 });
		for (let i = 0; i < 3; i++) expect(ledger.take(limits, next).granted).toBe(true);
		expect(ledger.take(limits, NOON).granted).toBe(false);
	});

	test("what was spent survives a restart", () => {
		const sql = storage();
		new Ledger(sql).settle({ millis: 5_000, bytes: 0 }, NOON);
		expect(new Ledger(sql).take(limits, NOON).granted).toBe(false);
	});
});
