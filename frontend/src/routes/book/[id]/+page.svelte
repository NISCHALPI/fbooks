<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import TagPicker from '#lib/components/TagPicker.svelte';
	import { errorCode, formatBytes } from '#lib/errors.js';
	import { loadTags, type Tag } from '#lib/tags.js';
	import { onMount } from 'svelte';
	import { dialogs, toasts } from '#lib/ui/overlays.svelte.js';
	import BookCover, { coverHue } from '#lib/components/BookCover.svelte';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import ChevronLeft from '@lucide/svelte/icons/chevron-left';
	import BookOpen from '@lucide/svelte/icons/book-open';
	import Download from '@lucide/svelte/icons/download';

	type Details = components['schemas']['BookDetails'];

	const id = $derived(page.params.id!);
	let d = $state.raw<Details | null>(null);
	let personal = $state.raw<Tag[]>([]);
	let missing = $state(false);
	let error = $state('');
	let busy = $state(false);

	async function load() {
		try {
			const [res, tags] = await Promise.all([
				server.GET('/api/books/{id}', { params: { path: { id } } }),
				loadTags('personal')
			]);
			if (res.data) [personal, d] = [tags, res.data];
			// Not there, or not an id at all.
			else if (res.response.status === 404 || res.response.status === 400) [d, missing] = [null, true];
			else throw new Error();
		} catch {
			error = 'Couldn’t load this book. Reload the page to try again.';
		}
	}
	onMount(() => void load());

	const params = $derived({ path: { id } });

	// Editing --------------------------------------------------------------------------------

	const EMPTY = {
		title: '',
		author: '',
		description: '',
		language: '',
		isbn: '',
		publisher: '',
		year: '',
		edition: ''
	};
	let editing = $state(false);
	let form = $state({ ...EMPTY });
	let formError = $state('');

	const problems: Record<string, string> = {
		title_required: 'A book needs a title.',
		author_required: 'A catalog book needs an author.',
		invalid_year: 'The year must be between 0 and 2999.',
		invalid_text: 'Something in there can’t be saved. Remove unusual characters and try again.'
	};

	function edit() {
		const b = d!.book;
		form = {
			title: b.title,
			author: b.author ?? '',
			description: b.description ?? '',
			language: b.language ?? '',
			isbn: b.isbn ?? '',
			publisher: b.publisher ?? '',
			year: b.published_year?.toString() ?? '',
			edition: b.edition ?? ''
		};
		formError = '';
		editing = true;
	}

	async function save(e: SubmitEvent) {
		e.preventDefault();
		if (busy) return;
		const year = form.year.trim();
		if (year && !/^\d{1,4}$/.test(year)) return void (formError = problems.invalid_year);
		busy = true;
		formError = '';
		const { year: _, ...text } = form;
		const res = await server
			.PUT('/api/books/{id}', {
				params,
				body: { ...text, published_year: year ? Number(year) : null }
			})
			.catch(() => null);
		if (res?.data) {
			d = res.data;
			editing = false;
			toasts.show('Saved.');
		} else {
			formError = problems[errorCode(res?.error)] ?? 'That didn’t work. Try again.';
		}
		busy = false;
	}

	// Tags and deleting ----------------------------------------------------------------------

	async function setPersonal(ids: string[]) {
		busy = true;
		error = '';
		const res = await server
			.PUT('/api/books/{id}/personal-tags', { params, body: { tag_ids: ids } })
			.catch(() => null);
		if (!res?.response.ok) error = 'Your tags couldn’t be saved. Try again.';
		await load();
		busy = false;
	}

	async function createPersonal(name: string) {
		busy = true;
		error = '';
		const res = await server
			.POST('/api/tags', { body: { scope: 'personal', name, parent_id: null } })
			.catch(() => null);
		if (res?.data) await setPersonal([...(d?.personal_tags ?? []), res.data.id]);
		else {
			error = 'Couldn’t create that tag.';
			busy = false;
		}
	}

	async function deleteBook() {
		const ok = await dialogs.ask({
			title: `Delete “${d?.book.title ?? 'this book'}”?`,
			body: 'The file is deleted for good. Your notes, highlights and reading time are kept. This can’t be undone.',
			confirm: 'Delete book',
			danger: true
		});
		if (!ok) return;
		busy = true;
		error = '';
		const res = await server.DELETE('/api/books/{id}', { params }).catch(() => null);
		if (res?.response.ok) {
			toasts.show(`Deleted “${d?.book.title ?? 'the book'}”.`);
			return void goto('/library', { replace: true });
		}
		error = 'That didn’t work. Try again.';
		busy = false;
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
	<a href="/library"><ChevronLeft size={16} class="sm:hidden" />Library</a>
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
			<a class="btn secondary read" href="/api/books/{b.id}/file?download=true" download><Download size={18} /> Download</a>
		</div>
		<div class="body">
			<header>
				<h1>{b.title}</h1>
				<p class="author">{b.author ?? 'Unknown author'}</p>
				<div class="facts">
					<span class="chip">{b.format.toUpperCase()}</span>
					<span class="chip">{formatBytes(b.size_bytes)}</span>
					{#if b.has_text_layer === false}<span class="chip">Scanned</span>{/if}
					{#if b.is_catalog}<span class="chip pub">Catalog book</span>{/if}
				</div>
			</header>

			{#if error}<p class="alert" role="alert">{error}</p>{/if}

			{#if editing}
				<form class="card" onsubmit={save} aria-label="Edit details">
					<label>Title <input bind:value={form.title} required maxlength="500" /></label>
					<label>Author <input bind:value={form.author} required={b.is_catalog} maxlength="500" /></label>
					<label>Description <textarea bind:value={form.description} rows="5" maxlength="5000"></textarea></label>
					<div class="pair">
						<label>Publisher <input bind:value={form.publisher} maxlength="200" /></label>
						<label>Year <input bind:value={form.year} inputmode="numeric" maxlength="4" /></label>
						<label>Edition <input bind:value={form.edition} maxlength="100" /></label>
						<label>ISBN <input bind:value={form.isbn} maxlength="32" /></label>
						<label>Language <input bind:value={form.language} maxlength="35" /></label>
					</div>
					{#if formError}<p class="alert" role="alert">{formError}</p>{/if}
					<div class="actions">
						<button class="btn" disabled={busy}>Save</button>
						<button type="button" class="btn secondary" onclick={() => (editing = false)}>Cancel</button>
					</div>
				</form>
			{:else}
				{#if b.description}<p class="desc">{b.description}</p>{/if}
				{#if b.publisher || b.published_year != null || b.edition || b.isbn || b.language}
					<dl>
						{#if b.publisher}<dt>Publisher</dt><dd>{b.publisher}</dd>{/if}
						{#if b.published_year != null}<dt>Year</dt><dd>{b.published_year}</dd>{/if}
						{#if b.edition}<dt>Edition</dt><dd>{b.edition}</dd>{/if}
						{#if b.isbn}<dt>ISBN</dt><dd>{b.isbn}</dd>{/if}
						{#if b.language}<dt>Language</dt><dd>{b.language}</dd>{/if}
					</dl>
				{/if}
				{#if b.can_edit}
					<div><button class="btn secondary" onclick={edit}>Edit details</button></div>
				{/if}
			{/if}

			{#if b.in_library}
				<section data-testid="my-tags">
					<h2>My tags</h2>
					<p class="muted text-sm">Only you can see these. <a href="/library/tags">Manage my tags</a></p>
					<TagPicker tags={personal} value={d.personal_tags} disabled={busy} onchange={setPersonal} oncreate={createPersonal} />
				</section>
			{/if}

			{#if b.is_owner}
				<section>
					<h2>Delete</h2>
					<p class="muted text-sm">Removes the book and its file for good. Your notes and highlights on it are kept.</p>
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
	dl {
		display: grid;
		grid-template-columns: max-content minmax(0, 1fr);
		gap: 0.25rem 1rem;
		margin: 0;
		font-size: 0.9rem;
	}
	dt {
		color: var(--muted);
	}
	dd {
		margin: 0;
	}
	form {
		display: grid;
		gap: 0.75rem;
		padding: 1rem;
	}
	form label {
		display: grid;
		gap: 0.3rem;
		min-width: 0;
		font-size: 0.875rem;
		font-weight: 500;
		color: var(--muted);
	}
	form input,
	form textarea {
		width: 100%;
		min-width: 0;
	}
	.pair {
		display: grid;
		gap: 0.75rem;
		grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr));
	}
</style>
