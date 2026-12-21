import { server } from './api/client';
import type { components } from './api/server-schema';

type Me = components['schemas']['Me'];

class Session {
	user = $state<Me | null>(null);
	loaded = $state(false);

	/** The owner can do everything an admin can. */
	get isAdmin() {
		return this.user?.role === 'owner' || this.user?.role === 'admin';
	}

	async load() {
		const { data } = await server.GET('/api/auth/me');
		this.user = data ?? null; // 401 => signed out
		this.loaded = true;
	}

	async logout() {
		await server.POST('/api/auth/logout');
		this.user = null;
	}
}

export const session = new Session();
