import { Container, getContainer } from "@cloudflare/containers";
import { handle, type GatewaySettings } from "./gateway";

interface Env extends GatewaySettings {
	LEYES: DurableObjectNamespace<LeyesContainer>;
}

export class LeyesContainer extends Container<Env> {
	override defaultPort = 8080;
	override sleepAfter = "5m";
	override enableInternet = false;

	constructor(ctx: DurableObjectState<{}>, env: Env) {
		super(ctx, env);
		// The server rejects any POST that does not carry this key.
		this.envVars = { LEYES_EDGE_KEY: env.EDGE_KEY ?? "" };
	}
}

export default {
	fetch(request, env, ctx): Promise<Response> {
		return handle(request, env, {
			backend: (forwarded) => getContainer(env.LEYES).fetch(forwarded),
			// The Cache API does nothing on workers.dev: caching needs a custom domain.
			store: caches.default,
			defer: (work) => ctx.waitUntil(work.catch(() => {})),
		});
	},
} satisfies ExportedHandler<Env>;
