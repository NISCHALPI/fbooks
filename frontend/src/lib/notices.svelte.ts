import { server } from '#lib/api/client.js';
import type { components } from '#lib/api/server-schema.js';

export type Notice = components['schemas']['Notice'];

/** fbooks sends no email: approvals, refusals and removals are told here (Q6). */
class Inbox {
	items = $state.raw<Notice[]>([]);
	unread = $state(0);

	async load() {
		const res = await server.GET('/api/notices').catch(() => null);
		if (!res?.data) return;
		this.items = res.data.items;
		this.unread = res.data.unread;
	}

	async read(ids: string[]) {
		if (!ids.length) return;
		await server.POST('/api/notices/read', { body: { ids } }).catch(() => null);
		await this.load();
	}
}
export const inbox = new Inbox();

export function sentence(n: Notice): string {
	const book = `“${n.book_title}”`;
	switch (n.kind) {
		case 'submission_approved':
			return `${book} was accepted into the catalog.`;
		case 'submission_rejected':
			return `${book} wasn’t accepted into the catalog.`;
		case 'removal_approved':
			return `${book} was removed from the catalog.`;
		case 'removal_refused':
			return `Your request to remove ${book} was refused.`;
		case 'catalog_book_removed':
			return `An admin removed ${book} from the catalog. Members who have it keep it.`;
		case 'catalog_book_taken_down':
			return `${book} was taken down and removed from every library.`;
		case 'personal_book_removed':
			return `An admin removed your book ${book}.`;
		default:
			return book;
	}
}
