<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { api } from '#lib/api/client.js';
	import type { components } from '#lib/api/schema.js';
	import TagTree from '#lib/components/TagTree.svelte';
	import CatalogCard from '#lib/components/CatalogCard.svelte';
	import BookPreview from '#lib/components/BookPreview.svelte';
	import { filterUrl, fromParams, loadTags, type Tag } from '#lib/tags.js';
	import { onMount } from 'svelte';
	import SearchIcon from '@lucide/svelte/icons/search';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';

	type Item = components['schemas']['CatalogItem'];
	type Shelf = components['schemas']['Shelf'];
	type Sort = 'newest' | 'title' | 'author' | 'popular';
	type Format = 'epub' | 'pdf';
	const PAGE = 48;
	// Shelves only help once there is more than a screenful to browse.
	const SHELVES_FROM = 8;
	const SORTS: { value: Sort; label: string }[] = [
		{ value: 'newest', label: 'Newest' },
		{ value: 'popular', label: 'Most added' },
		{ value: 'title', label: 'Title' },
		{ value: 'author', label: 'Author' }
	];
	const FORMATS: { value: Format | null; label: string }[] = [
		{ value: null, label: 'All' },
		{ value: 'epub', label: 'EPUB' },
		{ value: 'pdf', label: 'PDF' }
	];

	let tags = $state.raw<Tag[] | null>(null);
	let items = $state.raw<Item[]>([]);
	let shelves = $state.raw<Shelf[]>([]);
	let total = $state(0);
	let loading = $state(true);
	let loadedOnce = $state(false);
	let failed = $state(false);
	let notice = $state('');

	// Books added from this page, and those being added right now.
	let added = $state<Record<string, boolean>>({});
	let adding = $state<Record<string, boolean>>({});
	let previewing = $state.raw<Item | null>(null);

	const params = $derived(page.url.searchParams);
	const q = $derived(params.get('q') ?? '');
	const sort = $derived<Sort>(SORTS.find((s) => s.value === params.get('sort'))?.value ?? 'newest');
	const format = $derived<Format | null>(FORMATS.find((f) => f.value === params.get('format'))?.value ?? null);
	const selected = $derived(tags ? fromParams(tags, params) : []);
	const keep = $derived({
		...(sort !== 'newest' && { sort }),
		...(format && { format })
	} as Record<string, string>);
	const browsing = $derived(!q && !selected.length && !format && sort === 'newest');
	const showShelves = $derived(browsing && total >= SHELVES_FROM && shelves.length > 0);

	const owned = (i: Item) => i.in_library || !!added[i.book.id];

	let request = 0;
	let treeOpen = $state(false);
	$effect(() => {
		// Opens for a filtered link, and stays open when the last filter is removed.
		if (selected.length) treeOpen = true;
	});
	let timer: ReturnType<typeof setTimeout>;

	async function load(more = false) {
		const mine = ++request;
		loading = true;
		failed = false;
		const res = await api
			.GET('/api/catalog', {
				params: {
					query: {
						q,
						tag: selected,
						sort,
						format: format ?? undefined,
						limit: PAGE,
						offset: more ? items.length : 0
					}
				}
			})
			.catch(() => null);
		if (mine !== request) return; // a newer search has started
		if (res?.data) {
			// The order can shift between pages (a book was just added), so skip any already shown.
			const seen = new Set(items.map((i) => i.book.id));
			items = more ? [...items, ...res.data.items.filter((i) => !seen.has(i.book.id))] : res.data.items;
			total = res.data.total;
		} else failed = true;
		loading = false;
		loadedOnce = true;
	}

	let sentinel = $state<HTMLElement>();
	$effect(() => {
		if (!sentinel) return;
		const io = new IntersectionObserver(
			(entries) => {
				if (entries[0].isIntersecting && !loading && items.length < total) void load(true);
			},
			{ rootMargin: '800px 0px' }
		);
		io.observe(sentinel);
		return () => io.disconnect();
	});

	onMount(() => {
		loadTags('catalog')
			.then((t) => (tags = t))
			.catch(() => {
				failed = true;
				loading = false;
			});
		api
			.GET('/api/catalog/shelves')
			.then((r) => (shelves = r.data ?? []))
			.catch(() => {}); // shelves are extra; the grid still works without them
		return () => clearTimeout(timer);
	});

	$effect(() => {
		if (!tags) return;
		void q;
		void selected;
		void sort;
		void format;
		void load();
	});

	function navigate(url: string) {
		void goto(url, { replace: true, reset: false });
	}

	function search(value: string) {
		clearTimeout(timer);
		timer = setTimeout(() => navigate(filterUrl('/catalog', tags ?? [], selected, value.trim(), keep)), 200);
	}

	function setKeep(name: 'sort' | 'format', value: string | null) {
		const next = { ...keep };
		if (value) next[name] = value;
		else delete next[name];
		navigate(filterUrl('/catalog', tags ?? [], selected, q, next));
	}

	async function add(item: Item) {
		const id = item.book.id;
		if (adding[id] || owned(item)) return;
		adding[id] = true;
		notice = '';
		const res = await api
			.POST('/api/books/{book_id}/library', { params: { path: { book_id: id } } })
			.catch(() => null);
		adding[id] = false;
		if (res && !res.error) {
			added[id] = true;
			notice = `Added “${item.book.title}” to your library.`;
		} else notice = `Couldn’t add “${item.book.title}”. It may have been removed from the catalog.`;
	}
</script>

<svelte:head><title>Catalog · fbooks</title></svelte:head>

<div class="page-head">
	<h1>Catalog</h1>
	{#if loadedOnce && browsing && total}<span class="muted text-sm">{total} shared {total === 1 ? 'book' : 'books'}</span>{/if}
</div>

<p class="sr-only" aria-live="polite">{notice}</p>

<div class="layout">
	<aside>
		<label class="search">
			<SearchIcon size={17} class="icon" aria-hidden="true" />
			<input
				type="search"
				placeholder="Search titles, authors, tags"
				aria-label="Search the catalog"
				maxlength="200"
				value={q}
				oninput={(e) => search(e.currentTarget.value)}
				autocomplete="off"
			/>
		</label>
		<div class="controls">
			<label class="sort">
				<span class="sr-only">Sort by</span>
				<select value={sort} onchange={(e) => setKeep('sort', e.currentTarget.value === 'newest' ? null : e.currentTarget.value)}>
					{#each SORTS as s (s.value)}<option value={s.value}>{s.label}</option>{/each}
				</select>
			</label>
			<div class="segmented" role="group" aria-label="Format">
				{#each FORMATS as f (f.label)}
					<button aria-pressed={format === f.value} onclick={() => setKeep('format', f.value)}>{f.label}</button>
				{/each}
			</div>
		</div>
		{#if tags?.length}
			<details class="browse" bind:open={treeOpen}>
				<summary>Browse by tag</summary>
				<div class="pt-2"><TagTree {tags} {selected} {q} {keep} base="/catalog" /></div>
			</details>
		{/if}
	</aside>

	<div class="results">
		{#key notice}
			{#if notice}
				<p class="toast" class:bad={notice.startsWith('Couldn’t')} aria-hidden="true">{notice}</p>
			{/if}
		{/key}
		{#if failed}
			<p class="alert" role="alert">Couldn’t load the catalog. Reload the page to try again.</p>
		{:else if !loadedOnce}
			<ul class="grid" aria-busy="true" aria-label="Loading books">
				{#each { length: 10 } as _, i (i)}
					<li>
						<div class="skeleton aspect-[2/3]"></div>
						<div class="skeleton mt-3 h-4 w-4/5"></div>
						<div class="skeleton mt-1.5 h-3 w-1/2"></div>
					</li>
				{/each}
			</ul>
		{:else if !loading && !items.length}
			<div class="empty">
				<p class="muted">
					{q || selected.length || format
						? 'No books match. Try fewer words or tags.'
						: 'The catalog is empty. You can submit one of your books from its Details page.'}
				</p>
			</div>
		{:else}
			{#if showShelves}
				{#each shelves as shelf (shelf.tag_id)}
					<section class="shelf-section" aria-labelledby="shelf-{shelf.tag_id}">
						<div class="shelf-head">
							<h2 id="shelf-{shelf.tag_id}">{shelf.name}</h2>
							<a class="see-all" href={filterUrl('/catalog', tags ?? [], [shelf.tag_id])}>
								See all {shelf.total}<ChevronRight size={16} />
							</a>
						</div>
						<ul class="shelf">
							{#each shelf.items as i (i.book.id)}
								<li>
									<CatalogCard item={i} owned={owned(i)} adding={!!adding[i.book.id]} testid="shelf-book" onopen={(it) => (previewing = it)} onadd={add} />
								</li>
							{/each}
						</ul>
					</section>
				{/each}
				<h2 class="all-head">All books</h2>
			{:else if !browsing}
				<p class="muted mb-4 text-sm" aria-live="polite">{total} {total === 1 ? 'match' : 'matches'}</p>
			{/if}
			<ul class="grid" aria-busy={loading}>
				{#each items as i (i.book.id)}
					<li>
						<CatalogCard item={i} owned={owned(i)} adding={!!adding[i.book.id]} testid="catalog-book" onopen={(it) => (previewing = it)} onadd={add} />
					</li>
				{/each}
			</ul>
			{#if items.length < total}
				<div bind:this={sentinel} class="flex justify-center py-8">
					<button class="btn secondary" disabled={loading} onclick={() => load(true)}>{loading ? 'Loading…' : 'Show more'}</button>
				</div>
			{/if}
		{/if}
	</div>
</div>

<BookPreview
	item={previewing}
	tags={tags ?? []}
	owned={previewing ? owned(previewing) : false}
	adding={previewing ? !!adding[previewing.book.id] : false}
	onadd={add}
	onclose={() => (previewing = null)}
/>

<style>
	.layout {
		display: grid;
		/* minmax(0, …) so the scrolling shelves can't widen the page. */
		grid-template-columns: minmax(0, 1fr);
		gap: 1.5rem;
	}
	@media (min-width: 860px) {
		.layout {
			grid-template-columns: 15rem minmax(0, 1fr);
			gap: 2.5rem;
			align-items: start;
		}
		aside {
			position: sticky;
			top: 2rem;
		}
	}
	aside {
		display: grid;
		gap: 0.75rem;
		min-width: 0;
	}
	.search {
		position: relative;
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
	}
	.controls {
		display: grid;
		gap: 0.5rem;
	}
	/* Side by side when there's room (phones, tablets); stacked in the narrow desktop sidebar. */
	@media (max-width: 859px) {
		.controls {
			grid-template-columns: minmax(0, 1fr) auto;
		}
	}
	.sort {
		display: block;
	}
	.sort select {
		padding-right: 2rem;
	}
	.segmented {
		display: grid;
		grid-auto-flow: column;
		grid-auto-columns: 1fr;
		padding: 3px;
		border-radius: 10px;
		background: var(--sunken);
	}
	.segmented button {
		border: 0;
		background: transparent;
		color: var(--muted);
		font: inherit;
		font-size: 0.8rem;
		font-weight: 600;
		padding: 0 0.6rem;
		min-height: 32px;
		border-radius: 7px;
		cursor: pointer;
		transition:
			background-color 0.15s,
			color 0.15s;
	}
	.segmented button[aria-pressed='true'] {
		background: var(--surface);
		color: var(--ink);
		box-shadow: 0 1px 3px rgb(0 0 0 / 0.12);
	}
	.browse summary {
		min-height: 36px;
		display: flex;
		align-items: center;
		font-size: 0.875rem;
		font-weight: 600;
		color: var(--muted);
	}
	.toast {
		position: fixed;
		z-index: 20;
		left: 50%;
		bottom: calc(5.5rem + env(safe-area-inset-bottom));
		translate: -50% 0;
		width: max-content;
		max-width: calc(100% - 2rem);
		margin: 0;
		padding: 0.6rem 1rem;
		border-radius: 10px;
		background: var(--ink);
		color: var(--bg);
		font-size: 0.875rem;
		box-shadow: 0 6px 24px rgb(0 0 0 / 0.25);
		animation:
			toast-in 0.2s ease-out,
			toast-out 0.3s ease-in 3.5s forwards;
	}
	.toast.bad {
		background: var(--danger);
	}
	@media (min-width: 900px) {
		.toast {
			bottom: 2rem;
		}
	}
	@keyframes toast-in {
		from {
			opacity: 0;
			translate: -50% 0.5rem;
		}
	}
	@keyframes toast-out {
		to {
			opacity: 0;
			visibility: hidden;
		}
	}
	.shelf-section {
		margin-bottom: 1.75rem;
	}
	.shelf-head {
		display: flex;
		align-items: baseline;
		gap: 1rem;
		margin-bottom: 0.25rem;
	}
	h2 {
		margin: 0;
		font-family: var(--serif);
		font-size: 1.2rem;
		font-weight: 600;
	}
	.see-all {
		margin-left: auto;
		display: inline-flex;
		align-items: center;
		font-size: 0.875rem;
		font-weight: 600;
		text-decoration: none;
	}
	.see-all:hover {
		text-decoration: underline;
	}
	.shelf {
		list-style: none;
		margin: 0 -1rem;
		padding: 0.5rem 1rem 0.75rem;
		display: grid;
		grid-auto-flow: column;
		grid-auto-columns: clamp(118px, 30vw, 140px);
		gap: 1.25rem;
		overflow-x: auto;
		scroll-snap-type: x proximity;
		scroll-padding-inline: 1rem;
		scrollbar-width: none;
	}
	.shelf::-webkit-scrollbar {
		display: none;
	}
	.shelf li {
		scroll-snap-align: start;
	}
	.all-head {
		margin: 0.5rem 0 1rem;
		padding-top: 1.5rem;
		border-top: 1px solid var(--border);
	}
	.grid {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(140px, 1fr));
		gap: 2rem 1.25rem;
	}
	@media (max-width: 520px) {
		.grid {
			grid-template-columns: repeat(2, 1fr);
			gap: 1.5rem 1rem;
		}
	}
	.empty {
		padding: 3rem 1rem;
		text-align: center;
		border: 1.5px dashed var(--border-strong);
		border-radius: 16px;
	}
	.empty p {
		margin: 0;
	}
</style>
