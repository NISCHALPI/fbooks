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
	import Select from '#lib/ui/Select.svelte';
	import { tip } from '#lib/ui/tooltip.js';
	import { fullDate, timeAgo } from '#lib/time.js';
	import LayoutGrid from '@lucide/svelte/icons/layout-grid';
	import List from '@lucide/svelte/icons/list';
	import { fromParams, loadTags, type Tag } from '#lib/tags.js';
	import { uploads } from '#lib/upload.svelte.js';
	import { onMount, untrack } from 'svelte';
	import Search from '@lucide/svelte/icons/search';
	import X from '@lucide/svelte/icons/x';
	import Plus from '@lucide/svelte/icons/plus';
	import Tags from '@lucide/svelte/icons/tags';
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
	let tags = $state.raw<Tag[] | null>(null);
	let request = 0;

	// Search, sort and tags live in the URL, so a filtered view can be bookmarked and Back works.
	const params = $derived(page.url.searchParams);
	const q = $derived(params.get('q') ?? '');
	const sort = $derived<Sort>(
		(SORTS.some((s) => s.value === params.get('sort')) ? params.get('sort') : 'added') as Sort
	);
	const selected = $derived(tags ? fromParams(tags, params) : []);
	const filtered = $derived(q !== '' || selected.length > 0);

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
						sort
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
	});

	$effect(() => {
		if (!tags) return;
		void selected;
		void q;
		void sort;
		untrack(() => load());
	});

	// New uploads appear without a manual refresh.
	let seenAdded = uploads.added;
	let refresh: ReturnType<typeof setTimeout> | undefined;
	$effect(() => {
		if (uploads.added === seenAdded) return;
		seenAdded = uploads.added;
		clearTimeout(refresh);
		refresh = setTimeout(() => untrack(() => load()), 400);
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
	{#if total > 0 && !filtered}<span class="muted text-sm">{total} {total === 1 ? 'book' : 'books'}</span>{/if}
	<button class="btn ml-auto" onclick={() => picker.click()}><Plus size={18} /> Add books</button>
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
	<section class="card news" aria-label="New notices">
		<NoticeList notices={news.slice(0, 3)} />
		<div class="news-actions">
			{#if news.length > 3}<a href="/notices">All {news.length}</a>{/if}
			<button class="btn ghost" onclick={() => inbox.read(news.map((n) => n.id))}>Dismiss</button>
		</div>
	</section>
{/if}

{#if keptNotes || submissions}
	<p class="links mb-4 text-sm">
		{#if submissions}<a href="/library/submissions">Your submissions</a>{/if}
		{#if keptNotes}<a href="/library/notes">Notes from books you can no longer open</a>{/if}
	</p>
{/if}

{#if !filtered && shelf.length}
	<section class="mb-10" aria-labelledby="shelf-h">
		<h2 id="shelf-h" class="mb-3 text-lg">Continue reading</h2>
		<ul class="shelf">
			{#each shelf as b (b.id)}
				<li>
					<a href="/read/{b.id}" class="group block no-underline" data-sveltekit-preload-code="hover">
						<div class="transition-transform duration-200 group-hover:-translate-y-1">
							<BookCover id={b.id} title={b.title} author={b.author} hasCover={b.has_cover} format={b.format} progress={b.progress_percent} eager />
						</div>
						<span class="mt-2.5 line-clamp-1 font-serif text-[0.95rem] font-semibold text-ink">{b.title}</span>
						<span class="text-xs font-medium text-brass">{Math.round(b.progress_percent ?? 0)}% read</span>
					</a>
				</li>
			{/each}
		</ul>
	</section>
{/if}

{#if loadedOnce && (total > 0 || filtered)}
	<div class="toolbar">
		<label class="search">
			<span class="sr-only">Search your library</span>
			<Search size={17} class="icon" aria-hidden="true" />
			<input type="search" placeholder="Search by title or author" bind:value={typed} oninput={onType} autocomplete="off" />
			{#if typed}
				<button class="clear" onclick={clearSearch} aria-label="Clear search" use:tip={'Clear search'}><X size={16} /></button>
			{/if}
		</label>
		<Select value={sort} options={SORTS} label="Sort by" prefix="Sort:" align="end" onchange={(v) => setParam('sort', v === 'added' ? null : v)} />
		<div class="views" role="group" aria-label="View">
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
			<TagTree {tags} {selected} base="/library" {q} keep={sort === 'added' ? {} : { sort }} />
			<a class="text-sm" href="/library/tags">Manage my tags</a>
		</div>
	{/if}
	{#if filtered && loadedOnce}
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
	<ul class="grid-books" aria-busy="true" aria-label="Loading books">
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
		Nothing in your library matches{#if q} “{q}”{/if}{#if selected.length}{q ? ' with' : ''} these tags{/if}. Try other words, or fewer tags.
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
					<div class="thumb"><BookCover id={b.id} title={b.title} hasCover={b.has_cover} /></div>
					<div class="min-w-0">
						<div class="row-title">{b.title}{#if b.is_catalog}<span class="from-catalog">Catalog</span>{/if}</div>
						<div class="meta">{b.author ?? 'Unknown author'}</div>
					</div>
				</a>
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
	<ul class="grid-books" aria-busy={loading}>
		{#each books as b (b.id)}
			<li class:catalog={b.is_catalog} data-testid="library-book">
				<a class="book group" href="/read/{b.id}" data-sveltekit-preload-code="hover">
					<div class="art transition-transform duration-200 group-hover:-translate-y-1">
						<BookCover id={b.id} title={b.title} author={b.author} hasCover={b.has_cover} format={b.format} progress={b.progress_percent} />
					</div>
					<span class="title">{b.title}</span>
					<span class="meta">{b.author ?? 'Unknown author'}</span>
					<span class="sr-only">
						{#if b.progress_percent}{Math.round(b.progress_percent)}% read{/if}
					</span>
				</a>
				<div class="foot">
					{#if b.is_catalog}<span class="from-catalog">Catalog</span>{/if}
					<span use:tip={formatBytes(b.size_bytes)}>{b.format.toUpperCase()}</span>
					{#if b.has_text_layer === false}<span>scanned</span>{/if}
					<a class="details" href="/book/{b.id}">Details</a>
				</div>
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
	.views {
		display: inline-flex;
		padding: 3px;
		border-radius: 10px;
		background: var(--sunken);
	}
	.views button {
		display: grid;
		place-items: center;
		width: 34px;
		height: 34px;
		border: 0;
		border-radius: 7px;
		background: transparent;
		color: var(--muted);
		cursor: pointer;
	}
	.views button[aria-pressed='true'] {
		background: var(--surface);
		color: var(--ink);
		box-shadow: var(--shadow-1);
	}
	.rows {
		list-style: none;
		margin: 0;
		padding: 0;
		border: 1px solid var(--border);
		border-radius: 12px;
		background: var(--surface);
		box-shadow: var(--shadow-1);
		overflow: hidden;
	}
	.row {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 9rem 3.5rem 7.5rem auto;
		align-items: center;
		gap: 1rem;
		padding: 0.55rem 1rem 0.55rem 0.65rem;
		border-top: 1px solid var(--border);
		transition: background-color 0.12s;
	}
	.row:first-child {
		border-top: 0;
	}
	.row:hover {
		background: color-mix(in srgb, var(--sunken) 60%, transparent);
	}
	.row-main {
		display: flex;
		align-items: center;
		gap: 0.85rem;
		min-width: 0;
		color: inherit;
		text-decoration: none;
	}
	.thumb {
		width: 34px;
		flex: none;
	}
	.thumb :global(.cover) {
		border-radius: 2px 4px 4px 2px;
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
		gap: 0.55rem;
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
		font-size: 0.8rem;
		font-variant-numeric: tabular-nums;
		color: var(--muted);
	}
	.row .details {
		font-size: 0.85rem;
	}
	.row-format,
	.row-when {
		font-size: 0.8rem;
		color: var(--muted);
		white-space: nowrap;
	}
	@media (max-width: 760px) {
		.row {
			grid-template-columns: minmax(0, 1fr) 6.5rem auto;
		}
		.row-format,
		.row-when {
			display: none;
		}
	}
	@media (max-width: 460px) {
		.row {
			grid-template-columns: minmax(0, 1fr) auto;
		}
		.row-progress {
			display: none;
		}
	}
	.shelf {
		list-style: none;
		margin: 0 -1rem;
		padding: 0.5rem 1rem 1rem;
		display: grid;
		grid-auto-flow: column;
		grid-auto-columns: clamp(118px, 30vw, 150px);
		gap: 1.25rem;
		overflow-x: auto;
		scroll-snap-type: x proximity;
		scroll-padding-inline: 1rem;
		scrollbar-width: none;
	}
	.shelf li {
		scroll-snap-align: start;
	}
	.toolbar {
		display: flex;
		flex-wrap: wrap;
		gap: 0.6rem;
		margin-bottom: 1rem;
	}
	.search {
		position: relative;
		flex: 1 1 16rem;
		display: block;
	}
	.search :global(.icon) {
		position: absolute;
		left: 0.75rem;
		top: 50%;
		translate: 0 -50%;
		color: var(--muted);
		pointer-events: none;
	}
	.search input {
		padding-left: 2.3rem;
		padding-right: 2.3rem;
	}
	.search input::-webkit-search-cancel-button {
		display: none;
	}
	.clear {
		position: absolute;
		right: 0.35rem;
		top: 50%;
		translate: 0 -50%;
		display: grid;
		place-items: center;
		width: 30px;
		height: 30px;
		border: 0;
		border-radius: 6px;
		background: transparent;
		color: var(--muted);
		cursor: pointer;
	}
	.clear:hover {
		background: var(--sunken);
		color: var(--ink);
	}
	.count {
		display: inline-grid;
		place-items: center;
		min-width: 1.3rem;
		height: 1.3rem;
		padding: 0 0.3rem;
		border-radius: 999px;
		background: var(--accent);
		color: var(--accent-ink);
		font-size: 0.75rem;
	}
	.tag-panel {
		margin-bottom: 1.25rem;
		padding: 1rem 1.25rem;
		max-width: 28rem;
	}
	.grid-books {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(140px, 1fr));
		gap: 2rem 1.25rem;
	}
	@media (max-width: 520px) {
		.grid-books {
			grid-template-columns: repeat(2, 1fr);
			gap: 1.5rem 1rem;
		}
	}
	.book {
		display: grid;
		color: inherit;
		text-decoration: none;
	}
	.title {
		margin-top: 0.7rem;
		font-family: var(--serif);
		font-weight: 600;
		font-size: 0.95rem;
		line-height: 1.3;
		display: -webkit-box;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		-webkit-box-orient: vertical;
		overflow: hidden;
	}
	.meta {
		margin-top: 0.15rem;
		font-size: 0.85rem;
		color: var(--muted);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.news {
		display: grid;
		gap: 0.5rem;
		padding: 1rem 1.25rem;
		margin-bottom: 1.25rem;
	}
	.news-actions {
		display: flex;
		justify-content: flex-end;
		align-items: center;
		gap: 0.75rem;
	}
	.links {
		display: flex;
		flex-wrap: wrap;
		gap: 0.25rem 1.25rem;
	}
	.catalog .art :global(.cover) {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}
	.from-catalog {
		display: inline-block;
		padding: 0 0.4rem;
		border-radius: 5px;
		background: var(--accent-soft);
		color: var(--accent);
		font-family: var(--sans);
		font-size: 0.7rem;
		font-weight: 650;
	}
	.row-title .from-catalog {
		margin-left: 0.5rem;
		vertical-align: middle;
	}
	.foot {
		display: flex;
		align-items: center;
		gap: 0.5rem;
		margin-top: 0.25rem;
		font-size: 0.75rem;
		color: var(--muted);
		opacity: 0.85;
	}
	.details {
		margin-left: auto;
		padding: 0.35rem 0 0.35rem 0.5rem;
		color: var(--muted);
		font-weight: 500;
		text-decoration: none;
	}
	.details:hover {
		color: var(--accent);
		text-decoration: underline;
	}
	.dropzone {
		position: fixed;
		inset: 0;
		z-index: 40;
		display: grid;
		place-items: center;
		padding: 1rem;
		background: color-mix(in srgb, var(--bg) 80%, transparent);
		backdrop-filter: blur(4px);
		pointer-events: none;
		animation: fade 0.12s ease-out;
	}
	.dropzone > div {
		display: grid;
		justify-items: center;
		width: min(30rem, 100%);
		padding: 3rem 1.5rem;
		border: 2px dashed var(--accent);
		border-radius: 20px;
		background: var(--surface);
		color: var(--accent);
		text-align: center;
		box-shadow: var(--shadow);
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
