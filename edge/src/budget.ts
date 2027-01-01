/** What one UTC day may spend on the private service, so that a month stays inside the free tier of Cloud Run. */
export interface DailyLimits {
	requests: number;
	millis: number;
	bytes: number;
}

export interface BudgetSettings {
	DAILY_REQUESTS?: string;
	DAILY_SECONDS?: string;
	DAILY_MEGABYTES?: string;
}

export interface Spent {
	millis: number;
	bytes: number;
}

export type Grant = { granted: true } | { granted: false; retryAfter: number };

export interface Budget {
	take(limits: DailyLimits): Promise<Grant>;
	settle(spent: Spent): Promise<void>;
}

/** Cloud Run bills in steps of this size. */
export const BILLED_STEP_MS = 100;
const DAY_MS = 86_400_000;

/** The limits, or nothing if any is missing or is not a positive integer: a typing error must not mean «no limit». */
export function dailyLimits(settings: BudgetSettings): DailyLimits | undefined {
	const numbers = [settings.DAILY_REQUESTS, settings.DAILY_SECONDS, settings.DAILY_MEGABYTES].map((text) =>
		/^[1-9]\d{0,8}$/.test(text ?? "") ? Number(text) : undefined,
	);
	const [requests, seconds, megabytes] = numbers;
	if (!requests || !seconds || !megabytes) return undefined;
	return { requests, millis: seconds * 1000, bytes: megabytes * 1_000_000 };
}

type Value = string | number | null;
/** The part of the SQL interface of a Durable Object that is used. */
export interface Sql {
	exec(query: string, ...values: Value[]): { toArray(): Record<string, unknown>[] };
}

interface Day {
	day: number;
	requests: number;
	millis: number;
	bytes: number;
}

/** One row with what the current day has spent. */
export class Ledger {
	private today: Day;

	constructor(private readonly sql: Sql) {
		sql.exec(
			"CREATE TABLE IF NOT EXISTS spent (id INTEGER PRIMARY KEY CHECK (id = 1), day INTEGER, requests INTEGER, millis INTEGER, bytes INTEGER)",
		);
		const row = sql.exec("SELECT day, requests, millis, bytes FROM spent").toArray()[0];
		this.today = row ? (row as unknown as Day) : { day: 0, requests: 0, millis: 0, bytes: 0 };
	}

	/** Reserves one request and its shortest billing. */
	take(limits: DailyLimits, now: number): Grant {
		const spent = this.on(now);
		if (spent.requests >= limits.requests || spent.millis >= limits.millis || spent.bytes >= limits.bytes) {
			return { granted: false, retryAfter: Math.max(1, Math.ceil(((spent.day + 1) * DAY_MS - now) / 1000)) };
		}
		this.save({ ...spent, requests: spent.requests + 1, millis: spent.millis + BILLED_STEP_MS });
		return { granted: true };
	}

	/** Adds what the call spent over its reservation. */
	settle({ millis, bytes }: Spent, now: number): void {
		const spent = this.on(now);
		const billed = Math.max(BILLED_STEP_MS, Math.ceil(millis / BILLED_STEP_MS) * BILLED_STEP_MS);
		this.save({ ...spent, millis: spent.millis + billed - BILLED_STEP_MS, bytes: spent.bytes + bytes });
	}

	/** A clock that goes back does not open a day again. */
	private on(now: number): Day {
		const day = Math.floor(now / DAY_MS);
		return day > this.today.day ? { day, requests: 0, millis: 0, bytes: 0 } : this.today;
	}

	private save(next: Day): void {
		this.sql.exec(
			"INSERT OR REPLACE INTO spent (id, day, requests, millis, bytes) VALUES (1, ?, ?, ?, ?)",
			next.day,
			next.requests,
			next.millis,
			next.bytes,
		);
		this.today = next;
	}
}
