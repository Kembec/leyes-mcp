import { DurableObject } from "cloudflare:workers";
import { Ledger, type DailyLimits, type Grant, type Spent } from "./budget";

/** The single account of the day, shared by every location of the gateway. */
export class DailyBudget extends DurableObject<unknown> {
	private readonly ledger: Ledger;

	constructor(ctx: DurableObjectState, env: unknown) {
		super(ctx, env);
		this.ledger = new Ledger(ctx.storage.sql);
	}

	take(limits: DailyLimits): Grant {
		return this.ledger.take(limits, Date.now());
	}

	settle(spent: Spent): void {
		this.ledger.settle(spent, Date.now());
	}
}
