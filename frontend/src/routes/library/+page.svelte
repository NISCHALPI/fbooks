<script lang="ts">
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import CloudOff from '@lucide/svelte/icons/cloud-off';
	import RotateCw from '@lucide/svelte/icons/rotate-cw';
	import SearchX from '@lucide/svelte/icons/search-x';
	import BookPlus from '@lucide/svelte/icons/book-plus';
	import { server } from '#lib/api/client.js';
	import NoticeList from '#lib/components/NoticeList.svelte';
	import { inbox } from '#lib/notices.svelte.js';
	import type { components } from '#lib/api/server-schema.js';
	import { formatBytes } from '#lib/errors.js';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import BookCover from '#lib/components/BookCover.svelte';
	import TagTree from '#lib/components/TagTree.svelte';
	import BookTile from '#lib/components/BookTile.svelte';
	import ResumeRow from '#lib/components/ResumeRow.svelte';
	import TypeSelect from '#lib/components/TypeSelect.svelte';
	import TypeTabs from '#lib/components/TypeTabs.svelte';
	import {
		saveType,
		typeFromParams,
		typeLabel,
		typeQuery,
		type DocumentType,
		type TypeCount
	} from '#lib/documentTypes.js';
	import Select from '#lib/ui/Select.svelte';
	import { tip } from '#lib/ui/tooltip.js';
	import { fullDate, timeAgo } from '#lib/time.js';
	import LayoutGrid from '@lucide/svelte/icons/layout-grid';
	import List from '@lucide/svelte/icons/list';
	import { filterUrl, fromParams, loadTags, type Tag } from '#lib/tags.js';
	import { uploads } from '#lib/upload.svelte.js';
	import { onMount, untrack } from 'svelte';
	import Search from '@lucide/svelte/icons/search';
	import X from '@lucide/svelte/icons/x';
	import Plus from '@lucide/svelte/icons/plus';
	import Tags from '@lucide/svelte/icons/tags';
	import Compass from '@lucide/svelte/icons/compass';
	import Info from '@lucide/svelte/icons/info';
	import FileUp from '@lucide/svelte/icons/file-up';
	import { portal } from '#lib/ui/portal.js';

	type Book = components['schemas']['Book'];
	type Sort = 'added' | 'recent' | 'title' | 'author' | 'progress';
	const PAGE = 48;
	const SORTS: { value: Sort; label: string }[] = [
		{ value: 'added', label: 'Recently added' },
		{ value: 'recent', label: 'Recently read' },
		{ value: 'title', label: 'Title' },
		{ value: 'author', label: 'Author' },
		{ value: 'progress', label: 'Most read' }
	];

	// Grid of covers or a compact list; remembered on this device.
	const VIEW_KEY = 'fbooks-library-view';
	let view = $state<'grid' | 'list'>('grid');
	onMount(() => {
		try {
			if (localStorage.getItem(VIEW_KEY) === 'list') view = 'list';
		} catch {
			/* private mode */
		}
	});
	function setView(v: 'grid' | 'list') {
		view = v;
		try {
			localStorage.setItem(VIEW_KEY, v);
		} catch {
			/* private mode */
		}
	}

	let books = $state<Book[]>([]);
	let total = $state(0);
	let loading = $state(true);
	let loadedOnce = $state(false);
	let failed = $state(false);
	let shelf = $state<Book[]>([]);
	let counts = $state.raw<TypeCount[]>([]);
	let tags = $state.raw<Tag[] | null>(null);
	let request = 0;

	// Search, sort and tags live in the URL, so a filtered view can be bookmarked and Back works.
	const params = $derived(page.url.searchParams);
	const q = $derived(params.get('q') ?? '');
	const sort = $derived<Sort>(
		(SORTS.some((s) => s.value === params.get('sort')) ? params.get('sort') : 'added') as Sort
	);
	const selected = $derived(tags ? fromParams(tags, params) : []);
	const type = $derived(typeFromParams(params));
	const searching = $derived(q !== '' || selected.length > 0);
	const filtered = $derived(searching || !!type);
	const kept = $derived(counts.reduce((n, c) => n + c.count, 0));
	const keep = $derived({ ...(sort !== 'added' && { sort }), ...(type && { type }) } as Record<string, string>);

	let typed = $state(untrack(() => q));
	// Back, "Clear filters" and the Library link change the URL; the box follows. Changes the box made
	// itself are skipped, so text typed while one is landing is not replaced.
	let written: string | null = null; // the last q this box put in the URL
	$effect(() => {
		const v = q;
		untrack(() => {
			if (v !== written && typed.trim() !== v) typed = v;
			written = null;
		});
	});
	let tagsOpen = $state(false);
	$effect(() => {
		if (selected.length) tagsOpen = true;
	});

	function setParam(name: string, value: string | null) {
		const url = new URL(page.url.href);
		if (value) url.searchParams.set(name, value);
		else url.searchParams.delete(name);
		void goto(url, { replace: true, reset: false });
	}

	let debounce: ReturnType<typeof setTimeout> | undefined;
	function onType() {
		clearTimeout(debounce);
		debounce = setTimeout(() => {
			written = typed.trim();
			setParam('q', written || null);
		}, 200);
	}
	function clearSearch() {
		typed = '';
		clearTimeout(debounce);
		written = '';
		setParam('q', null);
	}

	async function loadCounts() {
		const res = await server.GET('/api/books/types').catch(() => null);
		if (res?.data) counts = res.data;
	}

	async function setType(book: Book, to: DocumentType | null) {
		const before = book.document_type;
		book.document_type = to;
		if (!(await saveType(book.id, to))) return void (book.document_type = before);
		void loadCounts();
		// Filtered by type, it has left the list. This also keeps the next page's offset right.
		const fits = !type || (type === 'none' ? !to : type === to);
		if (!fits && books.some((b) => b.id === book.id)) {
			books = books.filter((b) => b.id !== book.id);
			total--;
		}
	}

	async function load(more = false) {
		const mine = ++request;
		loading = true;
		failed = false;
		const res = await server
			.GET('/api/books', {
				params: {
					query: {
						limit: PAGE,
						offset: more ? books.length : 0,
						tag: selected,
						q: q || undefined,
						sort,
						...typeQuery(type)
					}
				}
			})
			.catch(() => null);
		if (mine !== request) return;
		const data = res?.data;
		if (data) {
			// The order can shift between pages (a book was just read), so skip any already shown.
			const seen = new Set(books.map((b) => b.id));
			books = more ? [...books, ...data.items.filter((b) => !seen.has(b.id))] : data.items;
			total = data.total;
		} else {
			failed = true;
		}
		loading = false;
		loadedOnce = true;
	}

	async function loadShelf() {
		const res = await server
			.GET('/api/books', { params: { query: { reading: true, sort: 'recent', limit: 12 } } })
			.catch(() => null);
		if (res?.data) shelf = res.data.items;
	}

	// Notes on books that are gone have a page of their own, linked only when there are some.
	let keptNotes = $state(false);
	let submissions = $state(false);
	const news = $derived(inbox.items.filter((n) => !n.read));

	onMount(() => {
		void server
			.GET('/api/notes')
			.then((r) => (keptNotes = !!r.data?.length))
			.catch(() => {});
		void server
			.GET('/api/submissions')
			.then((r) => (submissions = !!r.data?.length))
			.catch(() => {});
		void inbox.load();
		loadTags('personal')
			.then((t) => (tags = t))
			.catch(() => (tags = []));
		void loadShelf();
		void loadCounts();
	});

	$effect(() => {
		if (!tags) return;
		void selected;
		void q;
		void sort;
		void type;
		untrack(() => load());
	});

	// New uploads appear without a manual refresh.
	let seenAdded = uploads.added;
	let refresh: ReturnType<typeof setTimeout> | undefined;
	$effect(() => {
		if (uploads.added === seenAdded) return;
		seenAdded = uploads.added;
		clearTimeout(refresh);
		refresh = setTimeout(
			() =>
				untrack(() => {
					void load();
					void loadCounts();
				}),
			400
		);
	});

	// Infinite scroll: load the next page as the end of the grid comes near.
	let sentinel = $state<HTMLElement>();
	$effect(() => {
		if (!sentinel) return;
		const io = new IntersectionObserver(
			(entries) => {
				if (entries[0].isIntersecting && !loading && books.length < total) void load(true);
			},
			{ rootMargin: '800px 0px' }
		);
		io.observe(sentinel);
		return () => io.disconnect();
	});

	// Drop files anywhere on the page to upload them.
	let dragDepth = $state(0);
	const hasFiles = (e: DragEvent) => !!e.dataTransfer?.types.includes('Files');
	function onDragEnter(e: DragEvent) {
		if (!hasFiles(e)) return;
		e.preventDefault();
		dragDepth++;
	}
	function onDragOver(e: DragEvent) {
		if (hasFiles(e)) e.preventDefault();
	}
	function onDragLeave(e: DragEvent) {
		if (hasFiles(e)) dragDepth = Math.max(0, dragDepth - 1);
	}
	function onDrop(e: DragEvent) {
		if (!hasFiles(e)) return;
		e.preventDefault();
		dragDepth = 0;
		if (e.dataTransfer?.files.length) uploads.add(Array.from(e.dataTransfer.files));
	}
	let picker: HTMLInputElement;
</script>

<svelte:window ondragenter={onDragEnter} ondragover={onDragOver} ondragleave={onDragLeave} ondrop={onDrop} />
<svelte:head><title>Library · fbooks</title></svelte:head>

<div class="page-head">
	<h1>Library</h1>
	{#if kept}<span class="muted text-sm">{kept} {kept === 1 ? 'book' : 'books'}</span>{/if}
	<span class="ml-auto"></span>
	{#if submissions}<a class="btn ghost subs" href="/library/submissions">Your submissions</a>{/if}
	<button class="btn" onclick={() => picker.click()}><Plus size={18} /> Add books</button>
	<input
		bind:this={picker}
		class="sr-only"
		type="file"
		multiple
		accept=".pdf,.epub,application/pdf,application/epub+zip"
		aria-label="Choose PDF or EPUB files to add"
		tabindex="-1"
		onchange={() => {
			if (picker.files) uploads.add(Array.from(picker.files));
			picker.value = '';
		}}
	/>
</div>

{#if news.length}
	<section class="card news" aria-labelledby="news-h">
		<div class="news-head">
			<h2 id="news-h">New notices</h2>
			{#if news.length > 3}<a href="/notices">See all {news.length}</a>{/if}
			<button class="btn ghost small" onclick={() => inbox.read(news.map((n) => n.id))}>Dismiss</button>
		</div>
		<NoticeList notices={news.slice(0, 3)} />
	</section>
{/if}

{#if keptNotes}
	<p class="mb-6 text-sm"><a href="/library/notes">Notes from books you can no longer open</a></p>
{/if}

{#if !filtered && shelf.length}
	<section class="mb-8" aria-labelledby="shelf-h">
		<h2 id="shelf-h" class="mb-3 text-lg">Continue reading</h2>
		<ResumeRow books={shelf} />
	</section>
{/if}

{#if loadedOnce && (total > 0 || filtered)}
	<TypeTabs {counts} current={type} href={(t) => filterUrl('/library', tags ?? [], selected, q, { ...(sort !== 'added' && { sort }), ...(t && { type: t }) })} />
	<div class="toolbar">
		<label class="search-field">
			<span class="sr-only">Search your library</span>
			<Search size={17} class="icon" aria-hidden="true" />
			<input type="search" placeholder="Search by title or author" bind:value={typed} oninput={onType} autocomplete="off" />
			{#if typed}
				<button class="clear" onclick={clearSearch} aria-label="Clear search" use:tip={'Clear search'}><X size={16} /></button>
			{/if}
		</label>
		<Select value={sort} options={SORTS} label="Sort by" prefix="Sort:" align="end" onchange={(v) => setParam('sort', v === 'added' ? null : v)} />
		<div class="segmented icons" role="group" aria-label="View">
			<button aria-pressed={view === 'grid'} onclick={() => setView('grid')} aria-label="Grid view" use:tip={'Grid'}><LayoutGrid size={17} /></button>
			<button aria-pressed={view === 'list'} onclick={() => setView('list')} aria-label="List view" use:tip={'List'}><List size={17} /></button>
		</div>
		{#if tags?.length}
			<button class="btn secondary" aria-expanded={tagsOpen} onclick={() => (tagsOpen = !tagsOpen)}>
				<Tags size={17} /> Tags{#if selected.length}<span class="count">{selected.length}</span>{/if}
			</button>
		{/if}
	</div>
	{#if tagsOpen && tags?.length}
		<div class="card tag-panel">
			<TagTree {tags} {selected} base="/library" {q} {keep} />
			<a class="text-sm" href="/library/tags">Manage my tags</a>
		</div>
	{/if}
	{#if searching}
		<p class="muted mb-4 text-sm" aria-live="polite">
			{total} {total === 1 ? 'match' : 'matches'}
		</p>
	{/if}
{/if}

{#if failed}
	<EmptyState icon={CloudOff} title="Couldn’t load your library" tone="error">
		Check your connection, then try again.
		{#snippet actions()}<button class="btn secondary" onclick={() => load()}><RotateCw size={16} /> Try again</button>{/snippet}
	</EmptyState>
{:else if !loadedOnce}
	<ul class="book-grid" aria-busy="true" aria-label="Loading books">
		{#each { length: 12 } as _, i (i)}
			<li>
				<div class="skeleton aspect-[2/3]"></div>
				<div class="skeleton mt-3 h-4 w-4/5"></div>
				<div class="skeleton mt-1.5 h-3 w-1/2"></div>
			</li>
		{/each}
	</ul>
{:else if !loading && books.length === 0 && filtered}
	<EmptyState icon={SearchX} title="No books match">
		{#if searching}
			Nothing {type ? 'of this type' : 'in your library'} matches{#if q} “{q}”{/if}{#if selected.length}{q ? ' with' : ''} these tags{/if}. Try other words, or fewer filters.
		{:else if type === 'none'}
			Every book in your library has a type.
		{:else}
			You haven’t marked a book as this type yet. Set a book’s type on its details page.
		{/if}
		{#snippet actions()}<a class="btn secondary" href="/library">Clear filters</a>{/snippet}
	</EmptyState>
{:else if !loading && books.length === 0}
	<EmptyState icon={BookPlus} title="Nothing here yet">
		Drop a PDF or EPUB anywhere on this page, or choose files. Only you can open your uploads; admins can see their titles.
		{#snippet actions()}
			<a class="btn" href="/upload"><FileUp size={17} /> Upload your first book</a>
			<a class="btn secondary" href="/catalog">Explore shared books</a>
		{/snippet}
	</EmptyState>
{:else if view === 'list'}
	<ul class="rows" aria-busy={loading}>
		{#each books as b (b.id)}
			{@const pct = Math.round(b.progress_percent ?? 0)}
			<li class="row">
				<a class="row-main" href="/read/{b.id}" data-sveltekit-preload-code="hover">
					<div class="thumb"><BookCover id={b.id} title={b.title} hasCover={b.has_cover} type={b.document_type} /></div>
					<div class="min-w-0">
						<div class="row-title">{b.title}{#if b.is_catalog}<span class="from-catalog">Catalog</span>{/if}</div>
						<div class="meta">{b.author ?? 'Unknown author'}</div>
					</div>
				</a>
				<div class="row-type">
					{#if b.can_edit}
						<TypeSelect value={b.document_type ?? null} label="Type of {b.title}" quiet onchange={(t) => setType(b, t)} />
					{:else if b.document_type}
						<span class="fixed-type">{typeLabel(b.document_type)}</span>
					{/if}
				</div>
				<div class="row-progress" aria-label="{pct}% read">
					<span class="bar"><span style="width:{pct}%"></span></span>
					<span class="pct">{pct >= 100 ? 'Done' : pct ? `${pct}%` : 'New'}</span>
				</div>
				<span class="row-format" use:tip={formatBytes(b.size_bytes)}>{b.format.toUpperCase()}</span>
				<span class="row-when">
					{#if b.last_read_at}<span use:tip={fullDate(b.last_read_at)}>{timeAgo(b.last_read_at)}</span>{:else}<span class="opacity-60">Not opened</span>{/if}
				</span>
				<a class="details" href="/book/{b.id}">Details</a>
			</li>
		{/each}
	</ul>
	{#if books.length < total}
		<div bind:this={sentinel} class="flex justify-center py-8">
			<button class="btn secondary" disabled={loading} onclick={() => load(true)}>
				{loading ? 'Loading…' : 'Show more'}
			</button>
		</div>
	{/if}
{:else}
	<ul class="book-grid" aria-busy={loading}>
		{#each books as b (b.id)}
			<li data-testid="library-book">
				{#snippet fromCatalog()}
					<span class="cover-badge" use:tip={'From the catalog'}><Compass size={15} strokeWidth={2.2} /><span class="sr-only">Catalog</span></span>
				{/snippet}
				<BookTile
					book={b}
					href="/read/{b.id}"
					progress={b.progress_percent}
					note={b.progress_percent ? `${Math.round(b.progress_percent)}% read` : ''}
					corner={b.is_catalog ? fromCatalog : undefined}
				>
					{#snippet action()}
						<a class="icon-btn info" href="/book/{b.id}" aria-label="Details of {b.title}" use:tip={'Details'}><Info size={17} /></a>
					{/snippet}
				</BookTile>
			</li>
		{/each}
	</ul>
	{#if books.length < total}
		<div bind:this={sentinel} class="flex justify-center py-8">
			<button class="btn secondary" disabled={loading} onclick={() => load(true)}>
				{loading ? 'Loading…' : 'Show more'}
			</button>
		</div>
	{/if}
{/if}

{#if dragDepth > 0}
	<div class="dropzone" aria-hidden="true" use:portal>
		<div>
			<FileUp size={36} strokeWidth={1.6} />
			<p class="mt-3 font-serif text-xl font-semibold">Drop to add to your library</p>
			<p class="muted text-sm">PDF and EPUB</p>
		</div>
	</div>
{/if}

<style>
	/* On a phone, under the heading rather than squeezed in beside the button. */
	@media (max-width: 520px) {
		.subs {
			order: 1;
			flex-basis: 100%;
			justify-content: start;
			min-height: 32px;
			padding: 0;
			color: var(--accent);
		}
	}
	.rows {
		list-style: none;
		margin: 0;
		padding: 0;
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		background: var(--surface);
	}
	.row {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 10.5rem 8rem 3rem 7rem auto;
		align-items: center;
		gap: var(--space-16);
		padding: var(--space-8) var(--space-16) var(--space-8) var(--space-10);
		border-top: 1px solid var(--border);
		transition: background-color 0.12s;
	}
	.row:first-child {
		border-top: 0;
		border-radius: var(--radius-lg) var(--radius-lg) 0 0;
	}
	.row:last-child {
		border-radius: 0 0 var(--radius-lg) var(--radius-lg);
	}
	.row-type {
		min-width: 0;
		font-size: var(--text-14);
	}
	.fixed-type {
		padding-left: calc(var(--space-8) + 1px);
		font-weight: 500;
	}
	.info {
		width: 30px;
		height: 30px;
		margin-right: -6px;
	}
	.row:hover {
		background: color-mix(in srgb, var(--sunken) 60%, transparent);
	}
	.row-main {
		display: flex;
		align-items: center;
		gap: var(--space-14);
		min-width: 0;
		color: inherit;
		text-decoration: none;
	}
	.thumb {
		width: 34px;
		flex: none;
	}
	.thumb :global(.plain) {
		padding: 0;
	}
	.thumb :global(.plain span) {
		display: none;
	}
	.row-title {
		font-family: var(--serif);
		font-weight: 600;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.row-main:hover .row-title {
		color: var(--accent);
	}
	.row-progress {
		display: flex;
		align-items: center;
		gap: var(--space-8);
	}
	.row-progress .bar {
		flex: 1;
		height: 5px;
		border-radius: 3px;
		background: var(--sunken);
		overflow: hidden;
	}
	.row-progress .bar span {
		display: block;
		height: 100%;
		border-radius: 3px;
		background: var(--brass);
	}
	.pct {
		width: 2.6rem;
		text-align: right;
		font-size: var(--text-13);
		font-variant-numeric: tabular-nums;
		color: var(--muted);
	}
	.row .details {
		font-size: var(--text-14);
	}
	.row-format,
	.row-when {
		font-size: var(--text-13);
		color: var(--muted);
		white-space: nowrap;
	}
	@media (max-width: 760px) {
		.row {
			grid-template-columns: minmax(0, 1fr) 9.5rem auto;
		}
		.row-progress,
		.row-format,
		.row-when {
			display: none;
		}
	}
	/* The type goes under the title. */
	@media (max-width: 520px) {
		.row {
			grid-template-columns: minmax(0, 1fr) auto;
			row-gap: 0;
		}
		.row-type {
			grid-row: 2;
			padding-left: calc(34px + var(--space-6));
		}
		.row .details {
			grid-area: 1 / 2 / 3;
		}
	}
	.meta {
		margin-top: var(--space-2);
		font-size: var(--text-14);
		color: var(--muted);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.news {
		display: grid;
		gap: var(--space-12);
		padding: var(--space-16) var(--space-20);
		margin-bottom: var(--space-24);
	}
	.news-head {
		display: flex;
		align-items: center;
		gap: var(--space-12);
		margin-top: calc(-1 * var(--space-4));
	}
	.news-head h2 {
		margin: 0 auto 0 0;
		font-family: var(--sans);
		font-size: var(--text-14);
		font-weight: 600;
		color: var(--muted);
	}
	.news-head a {
		font-size: var(--text-14);
	}
	.from-catalog {
		display: inline-block;
		padding: 0 var(--space-6);
		border-radius: var(--radius-xs);
		background: var(--accent-soft);
		color: var(--accent);
		font-family: var(--sans);
		font-size: var(--text-11);
		font-weight: 600;
	}
	.row-title .from-catalog {
		margin-left: var(--space-8);
		vertical-align: middle;
	}
	.details {
		margin-left: auto;
		padding: var(--space-6) 0 var(--space-6) var(--space-8);
		color: var(--muted);
		font-weight: 500;
		text-decoration: none;
	}
	.details:hover {
		color: var(--accent);
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.dropzone {
		position: fixed;
		inset: 0;
		z-index: 40;
		display: grid;
		place-items: center;
		padding: var(--space-16);
		background: color-mix(in srgb, var(--bg) 80%, transparent);
		backdrop-filter: blur(4px);
		pointer-events: none;
		animation: fade 0.12s ease-out;
	}
	.dropzone > div {
		display: grid;
		justify-items: center;
		width: min(30rem, 100%);
		padding: var(--space-48) var(--space-24);
		border: 2px dashed var(--accent);
		border-radius: var(--radius-xl);
		background: var(--surface);
		color: var(--accent);
		text-align: center;
		box-shadow: var(--shadow-3);
	}
	.dropzone p {
		margin: 0;
	}
	@keyframes fade {
		from {
			opacity: 0;
		}
	}
</style>
