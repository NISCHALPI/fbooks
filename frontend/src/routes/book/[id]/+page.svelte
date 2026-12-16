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
	import { dialogs, toasts } from '#lib/ui/overlays.svelte.js';
	import BookCover, { coverHue } from '#lib/components/BookCover.svelte';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import ChevronLeft from '@lucide/svelte/icons/chevron-left';
	import BookOpen from '@lucide/svelte/icons/book-open';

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
	async function unpublish() {
		const ok = await dialogs.ask({
			title: 'Remove this book from the catalog?',
			body: 'Members who already added it will keep it. You can submit it again later.',
			confirm: 'Remove from catalog'
		});
		if (ok) void act(() => api.POST('/api/books/{book_id}/unpublish', { params }));
	}
	const add = () => act(() => api.POST('/api/books/{book_id}/library', { params }));

	// No question first: the toast offers Undo, which puts the book and your tags on it back.
	async function removeFromLibrary() {
		const title = d?.book.title ?? 'This book';
		const tags = d?.personal_tags ?? [];
		const here = params;
		if (!(await act(() => api.DELETE('/api/books/{book_id}/library', { params: here })))) return;
		toasts.show(`Removed “${title}” from your library.`, {
			action: {
				label: 'Undo',
				run: async () => {
					const back = await api.POST('/api/books/{book_id}/library', { params: here }).catch(() => null);
					if (!back?.response.ok) return void toasts.error(`Couldn’t put “${title}” back. It may have left the catalog.`);
					if (tags.length) await api.PUT('/api/books/{book_id}/personal-tags', { params: here, body: { tag_ids: tags } }).catch(() => null);
					toasts.show(`“${title}” is back in your library.`);
					if (here.path.book_id === id) await load();
				}
			}
		});
	}

	async function deleteBook() {
		const ok = await dialogs.ask({
			title: `Delete “${d?.book.title ?? 'this book'}”?`,
			body: 'The file, your reading progress, bookmarks and highlights are deleted for good. This can’t be undone.',
			confirm: 'Delete book',
			danger: true
		});
		if (!ok) return;
		busy = true;
		error = notice = '';
		const res = await api.DELETE('/api/books/{book_id}', { params }).catch(() => null);
		if (res?.response.ok) {
			toasts.show(`Deleted “${d?.book.title ?? 'the book'}”.`);
			return void goto('/library', { replace: true });
		}
		error =
			res?.response.status === 409
				? 'This book can’t be deleted while it’s in the catalog or in another member’s library.'
				: 'That didn’t work. Try again.';
		busy = false;
	}

	async function report() {
		const reason = await dialogs.prompt({
			title: 'Report this book',
			body: 'Only admins will see your report.',
			label: 'What’s wrong with it?',
			placeholder: 'For example: it’s a different book than the title says',
			confirm: 'Send report'
		});
		if (!reason) return;
		void act(
			() => api.POST('/api/books/{book_id}/report', { params, body: { reason } }),
			'Thanks. An admin will take a look.'
		);
	}

	async function takeDown() {
		const reason = await dialogs.prompt({
			title: `Take down “${d?.book.title ?? 'this book'}”?`,
			body: 'It leaves the catalog and every member’s library, and can’t be submitted again.',
			label: 'Reason (the owner will see this)',
			confirm: 'Take down',
			danger: true
		});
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

{#if d}
	<!-- A soft wash of the cover's colours behind the header. Decoration only. -->
	<div class="backdrop" aria-hidden="true" style="--h:{coverHue(d.book.title)}">
		{#if d.book.has_cover}<img src="/api/books/{d.book.id}/cover" alt="" />{/if}
	</div>
{/if}

<nav class="crumbs" aria-label="Breadcrumb">
	{#if d && !d.in_library && d.book.visibility === 'public'}
		<a href="/catalog"><ChevronLeft size={16} class="sm:hidden" />Catalog</a>
	{:else}
		<a href="/library"><ChevronLeft size={16} class="sm:hidden" />Library</a>
	{/if}
	{#if d}
		<ChevronRight size={14} class="sep" aria-hidden="true" />
		<span aria-current="page">{d.book.title}</span>
	{/if}
</nav>

{#if missing}
	<div class="py-10">
		<h1>Book not found</h1>
		<p class="muted">It may have been removed, or it isn’t shared with you.</p>
		<a class="btn secondary" href="/library">Back to your library</a>
	</div>
{:else if d}
	{@const b = d.book}
	<div class="layout">
		<div class="side">
			<div class="cover-wrap">
				<BookCover id={b.id} title={b.title} author={b.author} hasCover={b.has_cover} format={b.format} eager />
			</div>
			<a class="btn read" href="/read/{b.id}"><BookOpen size={18} /> Read</a>
		</div>
		<div class="body">
			<header>
				<h1>{b.title}</h1>
				<p class="author">{b.author ?? 'Unknown author'}</p>
				<div class="facts">
					<span class="chip">{b.format.toUpperCase()}</span>
					<span class="chip">{formatBytes(b.size_bytes)}</span>
					{#if b.has_text_layer === false}<span class="chip">Scanned</span>{/if}
					{#if b.visibility === 'public'}<span class="chip pub">In the catalog</span>{/if}
					<span class="muted text-sm">Uploaded by {b.is_owner ? 'you' : d.owner_name}</span>
				</div>
			</header>
			{#if b.description}<p class="desc">{b.description}</p>{/if}

			{#if error}<p class="alert" role="alert">{error}</p>{/if}
			{#if notice}<p class="notice" role="status">{notice}</p>{/if}

			{#if (d.in_library && !b.is_owner) || (!d.in_library && b.visibility === 'public') || (!b.is_owner && b.visibility === 'public') || (session.user?.role === 'admin' && b.visibility === 'public')}
				<div class="actions">
					{#if d.in_library}
						{#if !b.is_owner}
							<button class="btn secondary" disabled={busy} onclick={removeFromLibrary}>Remove from my library</button>
						{/if}
					{:else if b.visibility === 'public'}
						<button class="btn" disabled={busy} onclick={add}>Add to my library</button>
					{/if}
					{#if !b.is_owner && b.visibility === 'public'}
						<button class="btn ghost" disabled={busy} onclick={report}>Report</button>
					{/if}
					{#if session.user?.role === 'admin' && b.visibility === 'public'}
						<button class="btn danger" disabled={busy} onclick={takeDown}>Take down</button>
					{/if}
				</div>
			{/if}

			{#if b.visibility === 'public' && d.catalog_tags.length}
				<section>
					<h2>Catalog tags</h2>
					<div class="flex flex-wrap gap-2">
						{#each d.catalog_tags as t (t)}
							<a class="tag" href={filterUrl('/catalog', catalog, [t])}>{label(catalog, t)}</a>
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
					<p class="muted text-sm">Only you can see these. <a href="/library/tags">Manage my tags</a></p>
					<TagPicker tags={personal} value={d.personal_tags} disabled={busy} onchange={setPersonal} oncreate={createPersonal} />
				</section>
			{/if}

			{#if b.is_owner && b.visibility !== 'public'}
				<section>
					<h2>Delete</h2>
					<p class="muted text-sm">Removes the book and its file for good. Your notes and highlights on it go too.</p>
					<div><button class="btn danger" disabled={busy} onclick={deleteBook}>Delete book</button></div>
				</section>
			{/if}
		</div>
	</div>
{:else if error}
	<p class="alert" role="alert">{error}</p>
{:else}
	<div class="layout" aria-busy="true">
		<div class="side"><div class="skeleton aspect-[2/3]"></div></div>
		<div class="body">
			<div class="skeleton h-9 w-2/3"></div>
			<div class="skeleton h-5 w-1/3"></div>
			<div class="skeleton h-24 w-full"></div>
		</div>
	</div>
{/if}

<style>
	/* Keeps the backdrop's z-index: -1 above the page background. Only on this page: on others the
	   isolation would trap fixed overlays (the library's drop zone) under the top and tab bars. */
	:global(.content:has(> .backdrop)) {
		isolation: isolate;
	}
	.backdrop {
		position: absolute;
		z-index: -1;
		inset: 0 -1rem auto;
		height: 30rem;
		overflow: hidden;
		pointer-events: none;
		background: radial-gradient(60% 70% at 30% 20%, hsl(var(--h) 45% 55% / 0.35), transparent 70%);
		mask-image:
			linear-gradient(to bottom, #000 30%, transparent),
			linear-gradient(to right, transparent, #000 12%, #000 88%, transparent);
		mask-composite: intersect;
	}
	.backdrop img {
		width: 100%;
		height: 100%;
		object-fit: cover;
		filter: blur(70px) saturate(1.5);
		opacity: 0.4;
		scale: 1.3;
	}
	:global([data-theme='dark']) .backdrop img {
		opacity: 0.28;
	}
	@media (prefers-color-scheme: dark) {
		:global(:root:not([data-theme='light'])) .backdrop img {
			opacity: 0.28;
		}
	}
	.crumbs {
		position: relative;
		display: flex;
		align-items: center;
		gap: 0.35rem;
		min-width: 0;
		margin: -0.25rem 0 1.25rem;
		font-size: 0.875rem;
		color: var(--muted);
	}
	.crumbs a {
		display: inline-flex;
		align-items: center;
		gap: 0.15rem;
		flex: none;
		padding: 0.25rem 0.4rem;
		margin-left: -0.4rem;
		border-radius: 6px;
		color: var(--muted);
		font-weight: 500;
		text-decoration: none;
	}
	.crumbs a:hover {
		color: var(--ink);
		background: color-mix(in srgb, var(--sunken) 70%, transparent);
	}
	.crumbs :global(.sep) {
		flex: none;
		opacity: 0.6;
	}
	.crumbs span {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		color: var(--ink);
	}
	@media (max-width: 639px) {
		.crumbs :global(.sep),
		.crumbs span {
			display: none;
		}
	}
	.layout {
		display: grid;
		gap: 1.75rem;
	}
	.side {
		display: grid;
		gap: 1rem;
		width: min(11rem, 50%);
	}
	@media (min-width: 720px) {
		.layout {
			grid-template-columns: 14rem minmax(0, 1fr);
			gap: 3rem;
			align-items: start;
		}
		.side {
			width: auto;
			position: sticky;
			top: 2rem;
		}
	}
	.read {
		width: 100%;
		min-height: 44px;
	}
	.body {
		display: grid;
		gap: 1.5rem;
		min-width: 0;
		max-width: 44rem;
		overflow-wrap: anywhere;
	}
	h1 {
		margin: 0;
		font-size: clamp(1.7rem, 4vw, 2.4rem);
	}
	.author {
		margin: 0.35rem 0 0.9rem;
		font-size: 1.1rem;
		color: var(--muted);
	}
	.facts {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0.4rem 0.5rem;
	}
	.chip.pub {
		background: var(--accent-soft);
		border-color: transparent;
		color: var(--accent);
	}
	.desc {
		margin: 0;
		font-family: var(--serif);
		font-size: 1.02rem;
		line-height: 1.7;
		white-space: pre-wrap;
		max-width: 65ch;
	}
	.notice {
		margin: 0;
		padding: 0.65rem 1rem;
		border-radius: 8px;
		background: var(--accent-soft);
		color: var(--accent);
	}
	.actions {
		display: flex;
		gap: 0.5rem;
		flex-wrap: wrap;
	}
	section {
		display: grid;
		gap: 0.65rem;
		padding-top: 1.5rem;
		border-top: 1px solid var(--border);
	}
	h2 {
		margin: 0;
		font-family: var(--sans);
		font-size: 0.95rem;
		font-weight: 650;
		letter-spacing: 0;
	}
	section p,
	.body :global(.alert) {
		margin: 0;
	}
	.tag {
		padding: 0.3rem 0.75rem;
		border-radius: 999px;
		background: var(--sunken);
		border: 1px solid var(--border);
		color: var(--ink);
		font-size: 0.85rem;
		text-decoration: none;
	}
	.tag:hover {
		border-color: var(--accent);
		color: var(--accent);
	}
</style>
