import { server } from './api/client';
import type { components } from './api/server-schema';

type Me = components['schemas']['Me'];

class Session {
	user = $state<Me | null>(null);
	loaded = $state(false);
	/** The server couldn't say who is signed in: it, or the way to it, is down. */
	failed = $state(false);

	/** The owner can do everything an admin can. */
	get isAdmin() {
		return this.user?.role === 'owner' || this.user?.role === 'admin';
	}

	async load() {
		const res = await server.GET('/api/auth/me').catch(() => null);
		this.failed = !res?.data && res?.response.status !== 401;
		if (this.failed) return;
		this.user = res?.data ?? null; // 401 => signed out
		this.loaded = true;
	}
}

export const session = new Session();
