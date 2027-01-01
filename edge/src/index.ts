import { backendOrigin } from "./backend";
import { handle, type GatewaySettings } from "./gateway";
import { Identity } from "./identity";
import type { DailyBudget } from "./daily-budget";

export { DailyBudget } from "./daily-budget";

interface Env extends GatewaySettings {
	DAILY_BUDGET: DurableObjectNamespace<DailyBudget>;
	/** Secret: JSON key of an account that may only invoke the service. */
	GOOGLE_INVOKER_KEY?: string;
}

const request = (url: string, init: RequestInit): Promise<Response> => fetch(url, init);
/** One for the life of the isolate, so its token serves many requests. */
let identity: Identity | undefined;

function identityOf(env: Env): Identity | undefined {
	const audience = backendOrigin(env.BACKEND_URL);
	if (!env.GOOGLE_INVOKER_KEY || !audience) return undefined;
	identity ??= new Identity(env.GOOGLE_INVOKER_KEY, audience, request);
	return identity;
}

export default {
	fetch(incoming, env, ctx): Promise<Response> {
		// One for each call: after an exception a stub may stay broken, and the second attempt needs a good one.
		const account = () => env.DAILY_BUDGET.get(env.DAILY_BUDGET.idFromName("all"), { locationHint: "enam" });
		return handle(incoming, env, {
			request,
			identity: identityOf(env),
			budget: {
				take: async (limits) => account().take(limits),
				settle: async (spent) => account().settle(spent),
			},
			// The Cache API does nothing on workers.dev: caching needs a custom domain.
			store: caches.default,
			defer: (work) => ctx.waitUntil(work.catch(() => {})),
		});
	},
} satisfies ExportedHandler<Env>;
