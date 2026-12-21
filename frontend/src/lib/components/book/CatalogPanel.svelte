<script lang="ts">
	import { goto } from '$app/navigation';
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import TagPicker from '#lib/components/TagPicker.svelte';
	import { addToLibrary, askForRemoval, problem, removeFromLibrary } from '#lib/catalog.js';
	import { session } from '#lib/session.svelte.js';
	import { filterUrl, label, loadTags, type Tag } from '#lib/tags.js';
	import { dialogs, toasts } from '#lib/ui/overlays.svelte.js';
	import { onMount } from 'svelte';

	type Details = components['schemas']['BookDetails'];

	/** A catalog book: your library, and for admins, looking after it. */
	let { details, onchange }: { details: Details; onchange: () => void } = $props();

	const book = $derived(details.book);
	const info = $derived(details.catalog!);
	const status = $derived(book.catalog_status);
	const params = $derived({ path: { id: book.id } });
	let tags = $state.raw<Tag[]>([]);
	let busy = $state(false);

	onMount(() => {
		loadTags('catalog')
			.then((t) => (tags = t))
			.catch(() => {});
	});

	/** Runs a change, then shows the book as it now is. */
	async function change(request: () => Promise<{ response: Response; error?: unknown }>, done = '') {
		busy = true;
		const res = await request().catch(() => null);
		if (res?.response.ok) {
			if (done) toasts.show(done);
		} else toasts.error(problem(res?.error));
		busy = false;
		onchange();
	}

	async function add() {
		busy = true;
		const added = await addToLibrary(book.id);
		if (added) toasts.show('Added to your library.');
		else if (added === false) toasts.error('Couldn’t add it.');
		busy = false;
		onchange();
	}

	async function leave() {
		busy = true;
		const gone = status !== 'published';
		const removed = await removeFromLibrary(book.id, book.title, gone);
		busy = false;
		if (removed === null) return;
		if (!removed) return void toasts.error('That didn’t work. Try again.');
		toasts.show('Removed from your library.');
		// A removed book can only be opened while you have it.
		if (gone && !session.isAdmin) return void goto('/library', { replace: true });
		onchange();
	}

	async function report() {
		const reason = await dialogs.prompt({
			title: `Report “${book.title}”?`,
			label: 'What’s wrong with it? (admins will see this)',
			confirm: 'Send report'
		});
		if (!reason) return;
		await change(
			() => server.POST('/api/books/{id}/report', { params, body: { reason } }),
			'An admin will take a look.'
		);
	}

	async function ask() {
		const sent = await askForRemoval(book.id, book.title);
		if (sent === null) return;
		if (sent) toasts.show('Request sent.');
		else toasts.error('That didn’t work. Try again.');
		onchange();
	}

	// Looking after it ----------------------------------------------------------------------------

	const setTags = (tag_ids: string[]) => {
		if (!tag_ids.length) return void toasts.error('A catalog book needs at least one tag.');
		void change(() => server.PUT('/api/admin/books/{id}/tags', { params, body: { tag_ids } }));
	};

	async function takeOut() {
		const note = await dialogs.prompt({
			title: `Remove “${book.title}” from the catalog?`,
			body: 'Members who have it keep it. Nobody else can add it.',
			label: 'Note for whoever submitted it (optional)',
			confirm: 'Remove',
			optional: true,
			danger: true
		});
		if (note === null) return;
		await change(
			() => server.POST('/api/admin/books/{id}/remove', { params, body: { note } }),
			'Removed from the catalog.'
		);
	}

	async function takeDown() {
		const reason = await dialogs.prompt({
			title: `Take down “${book.title}”?`,
			body: 'It leaves the catalog and every member’s library for good, and the file can’t be submitted again.',
			label: 'Reason (members who had it will see this)',
			confirm: 'Take down',
			danger: true
		});
		if (!reason) return;
		busy = true;
		const res = await server
			.POST('/api/admin/books/{id}/takedown', { params, body: { reason } })
			.catch(() => null);
		busy = false;
		if (!res?.response.ok) return void toasts.error(problem(res?.error));
		toasts.show('Taken down.');
		void goto('/catalog', { replace: true });
	}

	const restore = () =>
		change(() => server.POST('/api/admin/books/{id}/restore', { params }), 'Back in the catalog.');

	// Editions: find the other one by title or ISBN.
	let linking = $state('');
	let matches = $state.raw<components['schemas']['CatalogItem'][]>([]);
	async function find() {
		const q = linking.trim();
		if (!q) return void (matches = []);
		const res = await server.GET('/api/catalog', { params: { query: { q, limit: 5 } } }).catch(() => null);
		if (q === linking.trim()) matches = (res?.data?.items ?? []).filter((i) => i.book.id !== book.id);
	}
	async function link(other_id: string) {
		linking = '';
		matches = [];
		await change(() => server.POST('/api/admin/books/{id}/editions', { params, body: { other_id } }));
	}
	const unlink = () => change(() => server.DELETE('/api/admin/books/{id}/editions', { params }));

	const setDownloads = (allowed: boolean) =>
		change(
			() => server.PUT('/api/admin/books/{id}/downloads', { params, body: { allowed } }),
			allowed ? 'Downloads allowed.' : 'Read-only now: it can be read here but not saved.'
		);
</script>

<section data-testid="catalog-actions">
	<h2>Catalog</h2>
	{#if status === 'pending'}
		<p>Waiting for review. <a href="/admin?tab=review">Open the review queue</a></p>
	{:else}
		{#if status === 'removed'}
			<p>This book is no longer in the catalog. Members who have it keep it.</p>
		{/if}
		<div class="row">
			{#if book.in_library}
				<button class="btn secondary" disabled={busy} onclick={leave}>Remove from my library</button>
			{:else if status === 'published'}
				<button class="btn" disabled={busy} onclick={add}>Add to my library</button>
			{/if}
			{#if status === 'published' && !info.you_submitted && !session.isAdmin}
				<button class="btn secondary" disabled={busy} onclick={report}>Report</button>
			{/if}
			{#if status === 'published' && info.you_submitted && !info.removal_requested}
				<button class="btn secondary" disabled={busy} onclick={ask}>Ask for removal</button>
			{/if}
		</div>
		{#if info.you_submitted}
			<p class="muted text-sm">
				You submitted this.{info.removal_requested ? ' You’ve asked for it to be removed.' : ''}
			</p>
		{/if}
	{/if}

	<p class="muted text-sm">
		{info.readers === 1 ? 'In 1 library' : `In ${info.readers} libraries`}{info.shared_by
			? ` · shared by ${info.shared_by}`
			: ''}
	</p>
	{#if info.tags.length && tags.length}
		<div class="row">
			{#each info.tags as id (id)}
				<a class="chip" href={filterUrl('/catalog', tags, [id])}>{label(tags, id)}</a>
			{/each}
		</div>
	{/if}

	{#if info.editions.length}
		<div>
			<h3>Other editions</h3>
			<ul>
				{#each info.editions as e (e.id)}
					<li>
						<a href="/book/{e.id}" data-sveltekit-reload>
							{[e.title, e.edition, e.published_year].filter(Boolean).join(' · ')}
						</a>
					</li>
				{/each}
			</ul>
		</div>
	{/if}
</section>

{#if session.isAdmin && status !== 'pending'}
	<section data-testid="catalog-admin">
		<h2>Looking after it</h2>
		<TagPicker {tags} value={info.tags} disabled={busy} onchange={setTags} />
		<label class="toggle">
			<input
				type="checkbox"
				role="switch"
				class="switch"
				aria-describedby="downloads-hint"
				checked={book.downloads_allowed}
				disabled={busy}
				onchange={(e) => setDownloads(e.currentTarget.checked)}
			/>
			<span>
				<span class="toggle-title">Allow downloads</span>
				<span id="downloads-hint" class="muted text-sm">Off makes it read-only: members read it here, and can’t save the file.</span>
			</span>
		</label>
		<label class="muted text-sm">
			Link another edition or a better scan
			<input type="search" bind:value={linking} oninput={find} placeholder="Search the catalog" />
		</label>
		{#if matches.length}
			<ul>
				{#each matches as m (m.book.id)}
					<li>
						<button class="btn ghost" onclick={() => link(m.book.id)}>
							{[m.book.title, m.book.edition, m.book.published_year].filter(Boolean).join(' · ')}
						</button>
					</li>
				{/each}
			</ul>
		{/if}
		<div class="row">
			{#if info.editions.length}
				<button class="btn secondary" disabled={busy} onclick={unlink}>Unlink editions</button>
			{/if}
			{#if status === 'published'}
				<button class="btn secondary" disabled={busy} onclick={takeOut}>Remove from catalog</button>
			{:else}
				<button class="btn secondary" disabled={busy} onclick={restore}>Restore</button>
			{/if}
			<button class="btn danger" disabled={busy} onclick={takeDown}>Take down</button>
		</div>
	</section>
{/if}

<style>
	section {
		display: grid;
		gap: var(--space-10);
		padding-top: var(--space-24);
		border-top: 1px solid var(--border);
	}
	h2,
	h3 {
		margin: 0;
		font-family: var(--sans);
		font-size: var(--text-15);
		font-weight: 600;
		letter-spacing: 0;
	}
	h3 {
		font-size: var(--text-14);
	}
	p {
		margin: 0;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	label {
		display: grid;
		gap: var(--space-6);
		max-width: 24rem;
	}
	.toggle {
		display: flex;
		align-items: flex-start;
		gap: var(--space-12);
		max-width: 32rem;
		cursor: pointer;
	}
	.toggle > span {
		display: grid;
		gap: var(--space-2);
	}
	.toggle-title {
		font-weight: 500;
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-8);
	}
	.chip {
		white-space: normal;
		text-decoration: none;
	}
</style>
