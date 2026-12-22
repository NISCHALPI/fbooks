<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import TypeSelect from '#lib/components/TypeSelect.svelte';
	import { saveType, typeLabel, type DocumentType } from '#lib/documentTypes.js';
	import { timeAgo } from '#lib/time.js';
	import TagPicker from '#lib/components/TagPicker.svelte';
	import CatalogPanel from '#lib/components/book/CatalogPanel.svelte';
	import DetailsFields from '#lib/components/book/DetailsFields.svelte';
	import Sharing from '#lib/components/book/Sharing.svelte';
	import { fromForm, toForm, type DetailsForm } from '#lib/details.js';
	import { errorCode, formatBytes } from '#lib/errors.js';
	import { loadTags, type Tag } from '#lib/tags.js';
	import { untrack } from 'svelte';
	import { dialogs, toasts } from '#lib/ui/overlays.svelte.js';
	import BookCover, { coverHue } from '#lib/components/BookCover.svelte';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import ChevronLeft from '@lucide/svelte/icons/chevron-left';
	import BookOpen from '@lucide/svelte/icons/book-open';
	import Download from '@lucide/svelte/icons/download';
	import Lock from '@lucide/svelte/icons/lock';
	import { tip } from '#lib/ui/tooltip.js';
	import Pencil from '@lucide/svelte/icons/pencil';

	type Details = components['schemas']['BookDetails'];

	const id = $derived(page.params.id!);
	let d = $state.raw<Details | null>(null);
	let personal = $state.raw<Tag[]>([]);
	let missing = $state(false);
	let error = $state('');
	let busy = $state(false);

	// Another edition is the same page with another book.
	async function load() {
		const wanted = id;
		try {
			const [res, tags] = await Promise.all([
				server.GET('/api/books/{id}', { params: { path: { id } } }),
				loadTags('personal')
			]);
			if (wanted !== id) return;
			if (res.data) [personal, d, missing] = [tags, res.data, false];
			// Not there, or not an id at all.
			else if (res.response.status === 404 || res.response.status === 400) [d, missing] = [null, true];
			else throw new Error();
		} catch {
			error = 'Couldn’t load this book. Reload the page to try again.';
		}
	}
	$effect(() => {
		void id;
		untrack(() => {
			editing = false;
			error = '';
			void load();
		});
	});

	const params = $derived({ path: { id } });

	// Editing --------------------------------------------------------------------------------

	let editing = $state(false);
	let form = $state<DetailsForm>(null!);
	let formError = $state('');

	const problems: Record<string, string> = {
		title_required: 'A book needs a title.',
		author_required: 'A catalog book needs an author.',
		invalid_year: 'The year must be between 0 and 2999.',
		invalid_text: 'Something in there can’t be saved. Remove unusual characters and try again.'
	};

	function edit() {
		form = toForm(d!.book);
		formError = '';
		editing = true;
	}

	async function save(e: SubmitEvent) {
		e.preventDefault();
		if (busy) return;
		const body = fromForm(form);
		if (!body) return void (formError = problems.invalid_year);
		busy = true;
		formError = '';
		const res = await server.PUT('/api/books/{id}', { params, body }).catch(() => null);
		if (res?.data) {
			d = res.data;
			editing = false;
			toasts.show('Saved.');
		} else {
			formError = problems[errorCode(res?.error)] ?? 'That didn’t work. Try again.';
		}
		busy = false;
	}

	async function setType(to: DocumentType | null) {
		const mine = d!;
		d = { ...mine, book: { ...mine.book, document_type: to } };
		if (!(await saveType(mine.book.id, to)) && d?.book.id === mine.book.id) d = mine;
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
			body:
				'The file is deleted for good. Your notes, highlights and reading time are kept. This can’t be undone.' +
				(d?.sharing?.state === 'pending'
					? ' The copy waiting for review stays; withdraw it first if you don’t want it shared.'
					: d?.sharing?.state === 'published'
						? ' The catalog keeps its own copy.'
						: ''),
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
	{@const pct = Math.round(b.progress_percent ?? 0)}
	{@const finished = (b.progress_percent ?? 0) >= 99.5}
	<div class="layout">
		<div class="side">
			<div class="cover-wrap">
				<BookCover id={b.id} title={b.title} author={b.author} hasCover={b.has_cover} format={b.format} type={b.document_type} eager />
			</div>
			<a class="btn read" href="/read/{b.id}"><BookOpen size={18} /> {pct && !finished ? 'Continue reading' : finished ? 'Read again' : 'Read'}</a>
			{#if pct}
				<div class="progress">
					<span class="track" aria-hidden="true"><span style:width="{pct}%"></span></span>
					<span>{finished ? 'Finished' : `${pct}% read`}{#if b.last_read_at}, last opened {timeAgo(b.last_read_at)}{/if}</span>
				</div>
			{/if}
			{#if b.downloads_allowed}
				<a class="btn secondary read" href="/api/books/{b.id}/file?download=true" download><Download size={18} /> Download</a>
			{/if}
		</div>
		<div class="body">
			<header>
				<h1>{b.title}</h1>
				<p class="author">{b.author ?? 'Unknown author'}</p>
				{#if b.is_catalog || !b.downloads_allowed}
					<div class="facts">
						{#if b.is_catalog}<span class="chip pub">Catalog book</span>{/if}
						{#if !b.downloads_allowed}
							<span class="chip" use:tip={'Read it here. Downloads are off for this book.'}><Lock size={13} /> Read-only</span>
						{/if}
					</div>
				{/if}
			</header>

			{#if error}<p class="alert" role="alert">{error}</p>{/if}

			{#if editing}
				<form class="card" onsubmit={save} aria-label="Edit details">
					<DetailsFields bind:form authorRequired={b.is_catalog} />
					{#if formError}<p class="alert" role="alert">{formError}</p>{/if}
					<div class="actions">
						<button class="btn" disabled={busy}>Save</button>
						<button type="button" class="btn secondary" onclick={() => (editing = false)}>Cancel</button>
					</div>
				</form>
			{:else}
				{#if b.description}<p class="desc">{b.description}</p>{/if}
				<dl>
					<div>
						<dt>Type</dt>
						<dd class:pick={b.can_edit}>
							{#if b.can_edit}
								<TypeSelect value={b.document_type ?? null} empty="Set a type" quiet onchange={setType} />
							{:else}
								{typeLabel(b.document_type) ?? 'Not set'}
							{/if}
						</dd>
					</div>
					<div><dt>Format</dt><dd>{b.format.toUpperCase()}{#if b.has_text_layer === false}, scanned{/if}</dd></div>
					<div><dt>Size</dt><dd>{formatBytes(b.size_bytes)}</dd></div>
					{#if b.publisher}<div><dt>Publisher</dt><dd>{b.publisher}</dd></div>{/if}
					{#if b.published_year != null}<div><dt>Year</dt><dd>{b.published_year}</dd></div>{/if}
					{#if b.edition}<div><dt>Edition</dt><dd>{b.edition}</dd></div>{/if}
					{#if b.isbn}<div><dt>ISBN</dt><dd>{b.isbn}</dd></div>{/if}
					{#if b.language}<div><dt>Language</dt><dd>{b.language}</dd></div>{/if}
				</dl>
				{#if b.can_edit}
					<div><button class="btn secondary small" onclick={edit}><Pencil size={15} /> Edit details</button></div>
				{/if}
			{/if}

			{#if d.sharing}
				<Sharing details={d} onchange={load} />
			{/if}

			{#if d.catalog}
				<CatalogPanel details={d} onchange={load} />
			{/if}

			{#if b.in_library}
				<section data-testid="my-tags">
					<h2>My tags</h2>
					<p class="muted text-sm">Only you can see these. <a href="/library/tags">Manage my tags</a></p>
					<TagPicker tags={personal} value={d.personal_tags} disabled={busy} onchange={setPersonal} oncreate={createPersonal} />
				</section>
			{/if}

			{#if b.is_owner}
				<section class="danger-zone">
					<div>
						<h2>Delete this book</h2>
						<p class="muted text-sm">Removes the book and its file for good. Your notes and highlights on it are kept.</p>
					</div>
					<button class="btn danger" disabled={busy} onclick={deleteBook}>Delete book</button>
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
		height: 24rem;
		overflow: hidden;
		pointer-events: none;
		background: radial-gradient(60% 70% at 30% 20%, hsl(var(--h) 45% 55% / 0.12), transparent 70%);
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
		opacity: 0.15;
		scale: 1.3;
	}
	:global([data-theme='dark']) .backdrop img {
		opacity: 0.16;
	}
	@media (prefers-color-scheme: dark) {
		:global(:root:not([data-theme='light'])) .backdrop img {
			opacity: 0.16;
		}
	}
	.crumbs {
		position: relative;
		display: flex;
		align-items: center;
		gap: var(--space-6);
		min-width: 0;
		margin: calc(-1 * var(--space-4)) 0 var(--space-20);
		font-size: var(--text-14);
		color: var(--muted);
	}
	.crumbs a {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		flex: none;
		padding: var(--space-4) var(--space-6);
		margin-left: calc(-1 * var(--space-6));
		border-radius: var(--radius-sm);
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
		gap: var(--space-28);
	}
	.side {
		display: grid;
		gap: var(--space-16);
		width: min(11rem, 50%);
	}
	@media (min-width: 720px) {
		.layout {
			grid-template-columns: 14rem minmax(0, 1fr);
			gap: var(--space-48);
			align-items: start;
		}
		.side {
			width: auto;
			position: sticky;
			top: 2rem;
		}
	}
	/* On a phone the cover and title share the first screen, with what to do right under them. */
	@media (max-width: 719px) {
		.layout {
			grid-template-columns: 6.5rem minmax(0, 1fr);
			gap: var(--space-20) var(--space-16);
			overflow-wrap: anywhere;
		}
		.layout .side,
		.layout .body {
			display: contents;
		}
		.side > *,
		.body > :global(*) {
			grid-column: 1 / -1;
		}
		.side > .cover-wrap,
		.side > .skeleton {
			order: -2;
			grid-column: 1;
		}
		.body > header {
			order: -1;
			grid-column: 2;
			align-self: center;
		}
		.layout h1 {
			font-size: var(--text-24);
		}
		.layout .author {
			margin-bottom: var(--space-8);
			font-size: var(--text-16);
		}
	}
	.read {
		width: 100%;
		min-height: 44px;
	}
	.body {
		display: grid;
		gap: var(--space-24);
		min-width: 0;
		max-width: 44rem;
		overflow-wrap: anywhere;
	}
	h1 {
		margin: 0;
		font-size: clamp(1.7rem, 4vw, 2.4rem);
	}
	.author {
		margin: var(--space-6) 0 var(--space-14);
		font-size: var(--text-18);
		color: var(--muted);
	}
	.facts {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-6) var(--space-8);
	}
	.chip.pub {
		background: var(--accent-soft);
		border-color: transparent;
		color: var(--accent);
	}
	.desc {
		margin: 0;
		font-family: var(--serif);
		font-size: var(--text-16);
		line-height: 1.7;
		white-space: pre-wrap;
		max-width: 65ch;
	}
	.actions {
		display: flex;
		gap: var(--space-8);
		flex-wrap: wrap;
	}
	section {
		display: grid;
		gap: var(--space-10);
	}
	section:not(.danger-zone) {
		padding-top: var(--space-24);
		border-top: 1px solid var(--border);
	}
	h2 {
		margin: 0;
		font-family: var(--sans);
		font-size: var(--text-15);
		font-weight: 600;
		letter-spacing: 0;
	}
	section p,
	.body :global(.alert) {
		margin: 0;
	}
	dl {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(9.5rem, 1fr));
		gap: var(--space-16) var(--space-24);
		margin: 0;
		padding: var(--space-16) 0;
		border-block: 1px solid var(--border);
	}
	dt {
		font-size: var(--text-13);
		color: var(--muted);
	}
	dd {
		margin: var(--space-2) 0 0;
		font-size: var(--text-15);
		font-weight: 500;
	}
	/* Lines the picker's text up with the others'. */
	.pick {
		margin: -2px 0 -5px calc(-1 * var(--space-8) - 1px);
	}
	.progress {
		display: grid;
		gap: var(--space-6);
		font-size: var(--text-13);
		color: var(--muted);
	}
	.track {
		height: 4px;
		border-radius: 999px;
		background: var(--border);
		overflow: hidden;
	}
	.track span {
		display: block;
		height: 100%;
		border-radius: inherit;
		background: var(--brass);
	}
	.danger-zone {
		grid-template-columns: minmax(0, 1fr) auto;
		align-items: center;
		gap: var(--space-8) var(--space-24);
		margin-top: var(--space-8);
		padding: var(--space-16) var(--space-20);
	}
	.danger-zone h2 {
		margin-bottom: var(--space-4);
	}
	@media (max-width: 559px) {
		.danger-zone {
			grid-template-columns: minmax(0, 1fr);
			justify-items: start;
		}
	}
	form {
		display: grid;
		gap: var(--space-12);
		padding: var(--space-16);
	}
</style>
