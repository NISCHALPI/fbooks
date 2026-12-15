import { api } from './api/client';
import type { components } from './api/schema';

type Me = components['schemas']['MeOut'];

class Session {
	user = $state<Me | null>(null);
	loaded = $state(false);

	async load() {
		const { data } = await api.GET('/api/auth/me');
		this.user = data ?? null; // 401 => signed out
		this.loaded = true;
	}

	async logout() {
		await api.POST('/api/auth/logout');
		this.user = null;
	}
}

export const session = new Session();
