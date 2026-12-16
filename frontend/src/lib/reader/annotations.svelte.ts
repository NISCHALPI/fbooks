import { api } from '#lib/api/client.js';
import type { components } from '#lib/api/schema.js';
import type { HighlightColor, Position } from './types.js';

export type Annotation = components['schemas']['AnnotationOut'];

/** One book's bookmarks and highlights, kept in step with the server. */
export class Annotations {
	items = $state<Annotation[]>([]);
	/** A short message when something couldn't be loaded or saved. */
	error = $state('');

	constructor(private bookId: string) {}

	get bookmarks() {
		return this.items.filter((a) => a.kind !== 'highlight');
	}
	get highlights() {
		return this.items.filter((a) => a.kind === 'highlight');
	}

	private get path() {
		return { book_id: this.bookId };
	}

	async load() {
		const { data } = await api
			.GET('/api/books/{book_id}/annotations', { params: { path: this.path } })
			.catch(() => ({ data: undefined }));
		if (data) this.items = data;
		else this.error = 'Your bookmarks and highlights couldn’t be loaded.';
	}

	async addBookmark(pos: Position) {
		return this.add({
			kind: 'bookmark',
			locator: pos.locator,
			percent: pos.percent,
			label: pos.label.slice(0, 300)
		});
	}

	async addHighlight(sel: Position & { quote: string }, color: HighlightColor) {
		const same = this.highlights.find((h) => h.locator === sel.locator);
		if (same) return this.update(same.id, { color });
		return this.add({
			kind: 'highlight',
			locator: sel.locator,
			percent: sel.percent,
			label: sel.label.slice(0, 300),
			quote: sel.quote.slice(0, 2000),
			color
		});
	}

	private async add(body: components['schemas']['AnnotationIn']) {
		this.error = '';
		const { data } = await api
			.POST('/api/books/{book_id}/annotations', { params: { path: this.path }, body })
			.catch(() => ({ data: undefined }));
		if (!data) {
			this.error = 'That couldn’t be saved. Check your connection and try again.';
			return null;
		}
		this.items = [...this.items, data].sort((a, b) => a.percent - b.percent);
		return data;
	}

	async update(id: string, body: components['schemas']['AnnotationPatch']) {
		this.error = '';
		const { data } = await api
			.PATCH('/api/books/{book_id}/annotations/{annotation_id}', {
				params: { path: { ...this.path, annotation_id: id } },
				body
			})
			.catch(() => ({ data: undefined }));
		if (!data) {
			this.error = 'That couldn’t be saved. Check your connection and try again.';
			return null;
		}
		this.items = this.items.map((a) => (a.id === id ? data : a));
		return data;
	}

	async remove(id: string) {
		this.error = '';
		const res = await api
			.DELETE('/api/books/{book_id}/annotations/{annotation_id}', {
				params: { path: { ...this.path, annotation_id: id } }
			})
			.catch(() => null);
		// 404: it was already deleted elsewhere, which is what was wanted.
		if (res && (res.response.ok || res.response.status === 404)) {
			this.items = this.items.filter((a) => a.id !== id);
		} else {
			this.error = 'That couldn’t be deleted. Check your connection and try again.';
		}
	}
}
