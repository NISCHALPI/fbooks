import { server } from '#lib/api/client.js';
import type { components } from '#lib/api/server-schema.js';

export type Tag = components['schemas']['Tag'];
export type Scope = 'catalog' | 'personal';

export async function loadTags(scope: Scope): Promise<Tag[]> {
	const { data } = await server.GET('/api/tags', { params: { query: { scope } } });
	if (!data) throw new Error('Could not load tags');
	return data;
}

function chain(tags: Tag[], id: string): Tag[] {
	const out: Tag[] = [];
	let t = tags.find((t) => t.id === id);
	while (t) {
		out.unshift(t);
		const parent = t.parent_id;
		t = tags.find((t) => t.id === parent);
	}
	return out;
}

/** "Science › Physics" */
export const label = (tags: Tag[], id: string) =>
	chain(tags, id)
		.map((t) => t.name)
		.join(' › ');

/** "science/physics": how a tag is written in the URL. Sibling names are unique ignoring case. */
export const toPath = (tags: Tag[], id: string) =>
	chain(tags, id)
		.map((t) => encodeURIComponent(t.name.toLowerCase()))
		.join('/');

/** The ids named by the `tag` parameters of a URL. Paths that no longer exist are dropped. */
export function fromParams(tags: Tag[], params: Pick<URLSearchParams, 'getAll'>): string[] {
	const ids = new Set<string>();
	for (const path of params.getAll('tag')) {
		let found: Tag | undefined;
		for (const segment of path.split('/')) {
			const parent = found?.id ?? null;
			found = tags.find(
				(t) => t.parent_id === parent && encodeURIComponent(t.name.toLowerCase()) === segment
			);
			if (!found) break;
		}
		if (found) ids.add(found.id);
	}
	return [...ids];
}

/** `keep` carries other settings (sort, format) along when the tags change. */
export function filterUrl(
	base: string,
	tags: Tag[],
	ids: string[],
	q = '',
	keep: Record<string, string> = {}
): string {
	const parts = ids.map(
		(id) => `tag=${encodeURIComponent(toPath(tags, id)).replaceAll('%2F', '/')}`
	);
	if (q) parts.push(`q=${encodeURIComponent(q)}`);
	for (const [k, v] of Object.entries(keep)) parts.push(`${k}=${encodeURIComponent(v)}`);
	return parts.length ? `${base}?${parts.join('&')}` : base;
}
