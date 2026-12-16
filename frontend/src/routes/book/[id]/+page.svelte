<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { api } from '#lib/api/client.js';
	import type { components } from '#lib/api/schema.js';
	import TagPicker from '#lib/components/TagPicker.svelte';
	import { formatBytes } from '#lib/errors.js';
	import { session } from '#lib/session.svelte.js';
	import { filterUrl, label, loadTags, type Tag } from '#lib/tags.js';
	import { onMount } from 'svelte';

	type Details = components['schemas']['BookDetails'];

	const id = $derived(page.params.id!);
	let d = $state.raw<Details | null>(null);
	let catalog = $state.raw<Tag[]>([]);
	let personal = $state.raw<Tag[]>([]);
	let chosen = $state.raw<string[]>([]);
	let missing = $state(false);
	let error = $state('');
	let notice = $state('');
	let busy = $state(false);

	async function load() {
		try {
			const [res, c, p] = await Promise.all([
				api.GET('/api/books/{book_id}/details', { params: { path: { book_id: id } } }),
				loadTags('catalog'),
				loadTags('personal')
			]);
			if (res.data) {
				[catalog, personal, d] = [c, p, res.data];
				chosen = res.data.catalog_tags;
			} else if (res.response.status === 404 || res.response.status === 422) {
				[d, missing] = [null, true];
			} else throw new Error();
		} catch {
			error = 'Couldn’t load this book. Reload the page to try again.';
		}
	}
	onMount(() => void load());

	async function act(call: () => Promise<{ response: Response }>, done = '') {
		busy = true;
		error = notice = '';
		const res = await call().catch(() => null);
		if (res?.response.ok) notice = done;
		else if (res?.response.status === 409)
			error = 'That isn’t possible any more, or other members still have this book in their library.';
		else error = 'That didn’t work. Try again.';
		await load();
		busy = false;
		return !!res?.response.ok;
	}

	const params = $derived({ path: { book_id: id } });

	const submit = () =>
		act(() =>
			api.POST('/api/books/{book_id}/submit', { params, body: { tag_ids: chosen } })
		);
	const withdraw = () => act(() => api.POST('/api/books/{book_id}/withdraw', { params }));
	const unpublish = () => {
		if (confirm('Remove this book from the catalog? Members who already added it will keep it.'))
			void act(() => api.POST('/api/books/{book_id}/unpublish', { params }));
	};
	const add = () => act(() => api.POST('/api/books/{book_id}/library', { params }));

	async function removeFromLibrary() {
		if (!confirm('Remove this book from your library? Your tags on it will be removed.')) return;
		await act(() => api.DELETE('/api/books/{book_id}/library', { params }));
	}

	async function deleteBook() {
		if (!confirm('Delete this book and its file for good?')) return;
		busy = true;
		error = notice = '';
		const res = await api.DELETE('/api/books/{book_id}', { params }).catch(() => null);
		if (res?.response.ok) return void goto('/library', { replace: true });
		error =
			res?.response.status === 409
				? 'This book can’t be deleted while it’s in the catalog or in another member’s library.'
				: 'That didn’t work. Try again.';
		busy = false;
	}

	function report() {
		const reason = prompt('What’s wrong with this book? Only admins will see this.')?.trim();
		if (!reason) return;
		void act(
			() => api.POST('/api/books/{book_id}/report', { params, body: { reason } }),
			'Thanks. An admin will take a look.'
		);
	}

	function takeDown() {
		const reason = prompt(
			'Take this book down? It leaves the catalog and every member’s library, and can’t be submitted again. Enter the reason the owner will see.'
		)?.trim();
		if (!reason) return;
		void act(() => api.POST('/api/admin/books/{book_id}/takedown', { params, body: { reason } }));
	}

	const setPersonal = (ids: string[]) =>
		act(() => api.PUT('/api/books/{book_id}/personal-tags', { params, body: { tag_ids: ids } }));

	async function createPersonal(name: string) {
		busy = true;
		error = '';
		const res = await api
			.POST('/api/tags', { body: { scope: 'personal', name, parent_id: null } })
			.catch(() => null);
		if (res?.data) await setPersonal([...(d?.personal_tags ?? []), res.data.id]);
		else {
			error = 'Couldn’t create that tag.';
			busy = false;
		}
	}
</script>

<svelte:head><title>{d?.book.title ?? 'Book'} · fbooks</title></svelte:head>

{#if missing}
	<h1>Book not found</h1>
	<p class="muted">It may have been removed, or it isn’t shared with you.</p>
	<p><a href="/library">Back to your library</a></p>
{:else if d}
	{@const b = d.book}
	<div class="layout">
		<div class="cover">
			{#if b.has_cover}
				<img src="/api/books/{b.id}/cover" alt="" />
			{:else}
				<span aria-hidden="true">{b.format.toUpperCase()}</span>
			{/if}
		</div>
		<div class="body">
			<div>
				<h1>{b.title}</h1>
				<div class="muted">{b.author ?? 'Unknown author'}</div>
				<div class="muted small">
					{b.format.toUpperCase()} · {formatBytes(b.size_bytes)} · uploaded by {b.is_owner ? 'you' : d.owner_name}
				</div>
			</div>
			{#if b.description}<p class="desc">{b.description}</p>{/if}

			{#if error}<p class="alert" role="alert">{error}</p>{/if}
			{#if notice}<p class="muted" role="status">{notice}</p>{/if}

			<div class="actions">
				<a class="btn" href="/read/{b.id}">Read</a>
				{#if d.in_library}
					{#if !b.is_owner}
						<button class="btn secondary" disabled={busy} onclick={removeFromLibrary}>Remove from my library</button>
					{/if}
				{:else if b.visibility === 'public'}
					<button class="btn secondary" disabled={busy} onclick={add}>Add to my library</button>
				{/if}
				{#if !b.is_owner && b.visibility === 'public'}
					<button class="btn secondary" disabled={busy} onclick={report}>Report</button>
				{/if}
				{#if session.user?.role === 'admin' && b.visibility === 'public'}
					<button class="btn secondary danger" disabled={busy} onclick={takeDown}>Take down</button>
				{/if}
			</div>

			{#if b.visibility === 'public' && d.catalog_tags.length}
				<section>
					<h2>Catalog tags</h2>
					<div class="chips">
						{#each d.catalog_tags as t (t)}
							<a href={filterUrl('/catalog', catalog, [t])}>{label(catalog, t)}</a>
						{/each}
					</div>
				</section>
			{/if}

			{#if b.is_owner}
				<section data-testid="sharing">
					<h2>Sharing</h2>
					{#if d.taken_down}
						<p class="alert">An admin took this book down: {d.reject_reason}</p>
						<p class="muted">Only you can read it, and it can’t be submitted again.</p>
					{:else if b.visibility === 'pending'}
						<p>Waiting for an admin to review it. Admins can read it until they decide.</p>
						<div><button class="btn secondary" disabled={busy} onclick={withdraw}>Withdraw</button></div>
					{:else if b.visibility === 'public'}
						<p>This book is in the catalog. Every member can find and read it.</p>
						<div><button class="btn secondary" disabled={busy} onclick={unpublish}>Remove from the catalog</button></div>
					{:else}
						{#if b.visibility === 'rejected'}
							<p class="alert">Not accepted: {d.reject_reason}</p>
						{/if}
						{#if catalog.length}
							<p class="muted">
								Only you can see this book. To offer it to other members, pick at least one tag and
								submit it. An admin reviews it first.
							</p>
							<TagPicker tags={catalog} value={chosen} disabled={busy} onchange={(ids) => (chosen = ids)} />
							<div><button class="btn secondary" disabled={busy || !chosen.length} onclick={submit}>Submit to catalog</button></div>
						{:else}
							<p class="muted">Only you can see this book. It can be submitted to the catalog once an admin has created some catalog tags.</p>
						{/if}
					{/if}
				</section>
			{/if}

			{#if d.in_library}
				<section data-testid="my-tags">
					<h2>My tags</h2>
					<p class="muted small">Only you can see these. <a href="/library/tags">Manage my tags</a></p>
					<TagPicker tags={personal} value={d.personal_tags} disabled={busy} onchange={setPersonal} oncreate={createPersonal} />
				</section>
			{/if}

			{#if b.is_owner && b.visibility !== 'public'}
				<div><button class="btn secondary danger" disabled={busy} onclick={deleteBook}>Delete book</button></div>
			{/if}
		</div>
	</div>
{:else if error}
	<p class="alert" role="alert">{error}</p>
{:else}
	<p class="muted">Loading…</p>
{/if}

<style>
	.layout {
		display: grid;
		gap: 1.5rem;
	}
	@media (min-width: 640px) {
		.layout {
			grid-template-columns: 12rem minmax(0, 1fr);
			align-items: start;
		}
	}
	.cover {
		width: 100%;
		max-width: 12rem;
		aspect-ratio: 2 / 3;
		border-radius: 6px;
		overflow: hidden;
		background: var(--surface);
		border: 1px solid var(--border);
		display: grid;
		place-items: center;
		font-family: var(--serif);
		font-size: 1.6rem;
		color: var(--muted);
	}
	.cover img {
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	.body {
		display: grid;
		gap: 1.25rem;
		min-width: 0;
		overflow-wrap: anywhere;
	}
	h1 {
		margin: 0 0 0.25rem;
	}
	h2 {
		margin: 0;
		font-size: 1.05rem;
	}
	section {
		display: grid;
		gap: 0.6rem;
	}
	section p,
	.desc,
	.body :global(.alert) {
		margin: 0;
	}
	.desc {
		white-space: pre-wrap;
	}
	.small {
		font-size: 0.85rem;
	}
	.actions,
	.chips {
		display: flex;
		gap: 0.5rem;
		flex-wrap: wrap;
	}
	.chips a {
		padding: 0.25rem 0.6rem;
		border: 1px solid var(--border);
		border-radius: 999px;
		font-size: 0.85rem;
		text-decoration: none;
	}
	.danger {
		color: var(--danger);
	}
</style>
