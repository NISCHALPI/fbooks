<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { api } from '#lib/api/client.js';
	import type { components } from '#lib/api/schema.js';
	import TagTree from '#lib/components/TagTree.svelte';
	import { filterUrl, fromParams, loadTags, type Tag } from '#lib/tags.js';
	import { onMount } from 'svelte';
	import BookCover from '#lib/components/BookCover.svelte';
	import SearchIcon from '@lucide/svelte/icons/search';
	import Check from '@lucide/svelte/icons/check';

	type Item = components['schemas']['CatalogItem'];
	const PAGE = 48;

	let tags = $state.raw<Tag[] | null>(null);
	let items = $state.raw<Item[]>([]);
	let total = $state(0);
	let loading = $state(true);
	let loadedOnce = $state(false);
	let failed = $state(false);

	const q = $derived(page.url.searchParams.get('q') ?? '');
	const selected = $derived(tags ? fromParams(tags, page.url.searchParams) : []);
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
				params: { query: { q, tag: selected, limit: PAGE, offset: more ? items.length : 0 } }
			})
			.catch(() => null);
		if (mine !== request) return; // a newer search has started
		if (res?.data) {
			items = more ? [...items, ...res.data.items] : res.data.items;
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
		return () => clearTimeout(timer);
	});

	$effect(() => {
		if (!tags) return;
		void q;
		void selected;
		void load();
	});

	function search(value: string) {
		clearTimeout(timer);
		timer = setTimeout(() => {
			void goto(filterUrl('/catalog', tags ?? [], selected, value.trim()), {
				replace: true,
				reset: false
			});
		}, 200);
	}
</script>

<svelte:head><title>Catalog · fbooks</title></svelte:head>

<div class="page-head">
	<h1>Catalog</h1>
	{#if loadedOnce && !q && !selected.length && total}<span class="muted text-sm">{total} shared {total === 1 ? 'book' : 'books'}</span>{/if}
</div>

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
		{#if tags?.length}
			<details class="browse" bind:open={treeOpen}>
				<summary>Browse by tag</summary>
				<div class="pt-2"><TagTree {tags} {selected} {q} base="/catalog" /></div>
			</details>
		{/if}
	</aside>

	<div class="results">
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
					{q || selected.length
						? 'No books match. Try fewer words or tags.'
						: 'The catalog is empty. You can submit one of your books from its Details page.'}
				</p>
			</div>
		{:else}
			{#if q || selected.length}
				<p class="muted mb-4 text-sm" aria-live="polite">{total} {total === 1 ? 'match' : 'matches'}</p>
			{/if}
			<ul class="grid" aria-busy={loading}>
				{#each items as i (i.book.id)}
					<li>
						<a class="book group" href="/book/{i.book.id}" data-testid="catalog-book">
							<div class="relative transition-transform duration-200 group-hover:-translate-y-1">
								<BookCover id={i.book.id} title={i.book.title} author={i.book.author} hasCover={i.book.has_cover} format={i.book.format} />
								{#if i.in_library}
									<span class="owned" title="In your library"><Check size={14} strokeWidth={3} /></span>
								{/if}
							</div>
							<span class="title">{i.book.title}</span>
							<span class="meta">{i.book.author ?? 'Unknown author'}</span>
							{#if i.in_library}<span class="sr-only">In your library</span>{/if}
						</a>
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

<style>
	.layout {
		display: grid;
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
		gap: 1rem;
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
	.browse summary {
		min-height: 36px;
		display: flex;
		align-items: center;
		font-size: 0.875rem;
		font-weight: 600;
		color: var(--muted);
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
	.book {
		display: grid;
		color: inherit;
		text-decoration: none;
	}
	.owned {
		position: absolute;
		top: 0.4rem;
		right: 0.4rem;
		display: grid;
		place-items: center;
		width: 22px;
		height: 22px;
		border-radius: 50%;
		background: var(--accent);
		color: var(--accent-ink);
		box-shadow: 0 1px 4px rgb(0 0 0 / 0.3);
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
