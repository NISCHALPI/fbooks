import { server } from '#lib/api/client.js';
import { errorCode } from '#lib/errors.js';
import { dialogs } from '#lib/ui/overlays.svelte.js';

const MESSAGES: Record<string, string> = {
	wrong_state: 'This changed in the meantime. Reload the page and look again.',
	already_in_catalog: 'This file is already in the catalog, or waiting for review.',
	file_blocked: 'This file was taken down and can’t be submitted again.',
	title_required: 'A book needs a title.',
	author_required: 'A catalog book needs an author.',
	tag_required: 'Pick at least one tag, or suggest one.',
	tag_not_found: 'One of those tags no longer exists. Pick again.',
	may_share_required: 'Tick the box to say you’re allowed to share it.',
	invalid_year: 'The year must be between 0 and 2999.',
	invalid_text: 'Something in there can’t be saved. Remove unusual characters and try again.',
	invalid_isbn: 'That doesn’t look like an ISBN. It has 10 or 13 digits.',
	lookup_unavailable: 'Open Library and Crossref couldn’t be reached. Fill the details in yourself, or try later.',
	rate_limited: 'Too many tries. Wait a while and try again.',
	name_taken: 'There’s already a tag with that name there.',
	too_deep: 'Tags can’t go that deep.'
};

/** A sentence for what the server refused. */
export const problem = (body: unknown) => MESSAGES[errorCode(body)] ?? 'That didn’t work. Try again.';

/**
 * Adds a catalog book, asking first if you have your own copy of the file.
 * Says whether it was added; `null` if you decided against it.
 */
export async function addToLibrary(id: string): Promise<boolean | null> {
	const add = (anyway: boolean) =>
		server
			.POST('/api/books/{id}/library', { params: { path: { id }, query: { anyway } } })
			.catch(() => null);
	let res = await add(false);
	if (res && errorCode(res.error) === 'already_yours') {
		const ok = await dialogs.ask({
			title: 'You already have this',
			body: 'Your own copy of this file is in your library. Add the catalog one as well?',
			confirm: 'Add it too',
			cancel: 'Keep just mine'
		});
		if (!ok) return null;
		res = await add(true);
	}
	return !!res?.response.ok;
}

/** Asks first if the book can't be added again (Q18). Says whether it was removed, or `null`. */
export async function removeFromLibrary(
	id: string,
	title: string,
	gone: boolean
): Promise<boolean | null> {
	if (gone) {
		const ok = await dialogs.ask({
			title: `Remove “${title}”?`,
			body: 'It’s no longer in the catalog, so you won’t be able to add it again. Your notes and highlights are kept.',
			confirm: 'Remove',
			danger: true
		});
		if (!ok) return null;
	}
	const res = await server
		.DELETE('/api/books/{id}/library', { params: { path: { id } } })
		.catch(() => null);
	return !!res?.response.ok;
}

/** Asks why, then asks the admins to remove your accepted book. Says whether it was sent. */
export async function askForRemoval(id: string, title: string): Promise<boolean | null> {
	const reason = await dialogs.prompt({
		title: `Ask to remove “${title}”?`,
		body: 'Only an admin can remove an accepted book. Members who already have it keep it.',
		label: 'Why (admins will see this)',
		confirm: 'Send request'
	});
	if (!reason) return null;
	const res = await server
		.POST('/api/submissions/{id}/removal-request', { params: { path: { id } }, body: { reason } })
		.catch(() => null);
	return !!res?.response.ok;
}
