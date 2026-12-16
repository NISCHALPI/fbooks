<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { api } from '#lib/api/client.js';
	import type { components } from '#lib/api/schema.js';
	import TagTree from '#lib/components/TagTree.svelte';
	import { filterUrl, fromParams, loadTags, type Tag } from '#lib/tags.js';
	import { onMount } from 'svelte';

	type Item = components['schemas']['CatalogItem'];
	const PAGE = 48;

	let tags = $state.raw<Tag[] | null>(null);
	let items = $state.raw<Item[]>([]);
	let total = $state(0);
	let loading = $state(true);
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
	}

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
		}, 250);
	}
</script>

<svelte:head><title>Catalog · fbooks</title></svelte:head>

<h1>Catalog</h1>

<div class="layout">
	<aside>
		<input
			type="search"
			placeholder="Search the catalog"
			aria-label="Search the catalog"
			maxlength="200"
			value={q}
			oninput={(e) => search(e.currentTarget.value)}
		/>
		{#if tags?.length}
			<details bind:open={treeOpen}>
				<summary>Browse by tag</summary>
				<TagTree {tags} {selected} {q} base="/catalog" />
			</details>
		{/if}
	</aside>

	<div class="results">
		{#if failed}
			<p class="alert" role="alert">Couldn’t load the catalog. Reload the page to try again.</p>
		{:else if !loading && !items.length}
			<p class="muted">
				{q || selected.length
					? 'No books match. Try fewer words or tags.'
					: 'The catalog is empty. You can submit one of your books from its Details page.'}
			</p>
		{:else}
			<ul class="grid" aria-busy={loading}>
				{#each items as i (i.book.id)}
					<li>
						<a class="book" href="/book/{i.book.id}" data-testid="catalog-book">
							<div class="cover">
								{#if i.book.has_cover}
									<img src="/api/books/{i.book.id}/cover" alt="" loading="lazy" decoding="async" />
								{:else}
									<span class="fallback" aria-hidden="true">{i.book.format.toUpperCase()}</span>
								{/if}
							</div>
							<span class="title">{i.book.title}</span>
							<span class="meta muted">{i.book.author ?? 'Unknown author'}</span>
							{#if i.in_library}<span class="meta muted">In your library</span>{/if}
						</a>
					</li>
				{/each}
			</ul>
			{#if items.length < total}
				<p class="more"><button class="btn secondary" disabled={loading} onclick={() => load(true)}>Show more</button></p>
			{/if}
		{/if}
	</div>
</div>

<style>
	.layout {
		display: grid;
		gap: 1.5rem;
	}
	@media (min-width: 760px) {
		.layout {
			grid-template-columns: 15rem minmax(0, 1fr);
			align-items: start;
		}
	}
	aside {
		display: grid;
		gap: 0.75rem;
		min-width: 0;
	}
	summary {
		min-height: 36px;
		cursor: pointer;
		font-weight: 600;
	}
	input {
		min-height: 44px;
		padding: 0.5rem 0.75rem;
		border: 1px solid var(--border);
		border-radius: var(--radius);
		background: var(--bg);
		color: var(--ink);
		font: inherit;
		min-width: 0;
	}
	.grid {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(140px, 1fr));
		gap: 1.5rem 1.25rem;
	}
	.book {
		display: grid;
		gap: 0.2rem;
		color: inherit;
		text-decoration: none;
	}
	.cover {
		aspect-ratio: 2 / 3;
		border-radius: 6px;
		overflow: hidden;
		background: var(--surface);
		border: 1px solid var(--border);
		display: grid;
		place-items: center;
	}
	.cover img {
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	.fallback {
		font-family: var(--serif);
		font-size: 1.6rem;
		color: var(--muted);
	}
	.title {
		margin-top: 0.4rem;
		font-family: var(--serif);
		font-weight: 600;
		line-height: 1.25;
		overflow-wrap: anywhere;
	}
	.meta {
		font-size: 0.85rem;
		overflow-wrap: anywhere;
	}
	.more {
		text-align: center;
		margin-top: 2rem;
	}
</style>
