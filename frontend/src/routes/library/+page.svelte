<script lang="ts">
	import { api } from '#lib/api/client.js';
	import type { components } from '#lib/api/schema.js';
	import { formatBytes } from '#lib/errors.js';
	import { page } from '$app/state';
	import TagTree from '#lib/components/TagTree.svelte';
	import { fromParams, loadTags, type Tag } from '#lib/tags.js';
	import { onMount } from 'svelte';

	type Book = components['schemas']['BookOut'];
	const PAGE = 48;

	let books = $state<Book[]>([]);
	let total = $state(0);
	let loading = $state(true);
	let failed = $state(false);
	let tags = $state.raw<Tag[] | null>(null);
	const selected = $derived(tags ? fromParams(tags, page.url.searchParams) : []);
	let request = 0;
	let treeOpen = $state(false);
	$effect(() => {
		// Opens for a filtered link, and stays open when the last filter is removed.
		if (selected.length) treeOpen = true;
	});

	async function load(more = false) {
		const mine = ++request;
		loading = true;
		failed = false;
		const res = await api
			.GET('/api/books', {
				params: { query: { limit: PAGE, offset: more ? books.length : 0, tag: selected } }
			})
			.catch(() => null);
		if (mine !== request) return;
		const data = res?.data;
		if (data) {
			books = more ? [...books, ...data.items] : data.items;
			total = data.total;
		} else {
			failed = true;
		}
		loading = false;
	}

	onMount(() => {
		loadTags('personal')
			.then((t) => (tags = t))
			.catch(() => (tags = []));
	});

	$effect(() => {
		if (!tags) return;
		void selected;
		void load();
	});
</script>

<svelte:head><title>Library · fbooks</title></svelte:head>

<div class="head">
	<h1>Your library</h1>
	{#if total > 0}<span class="muted">{total} {total === 1 ? 'book' : 'books'}</span>{/if}
	<a class="btn" href="/upload">Upload books</a>
</div>

{#if tags?.length}
	<details class="filter" bind:open={treeOpen}>
		<summary>Filter by my tags</summary>
		<TagTree {tags} {selected} base="/library" />
		<p><a href="/library/tags">Manage my tags</a></p>
	</details>
{/if}

{#if failed}
	<p class="alert" role="alert">
		Couldn't load your library. <button class="link" onclick={() => load()}>Try again</button>
	</p>
{:else if !loading && books.length === 0 && selected.length}
	<p class="muted">No books in your library have all of these tags.</p>
{:else if !loading && books.length === 0}
	<div class="card empty">
		<h2>Nothing here yet</h2>
		<p class="muted">Upload a PDF or EPUB to start your library. Only you can see your uploads.</p>
		<a class="btn" href="/upload">Upload your first book</a>
	</div>
{:else}
	<ul class="grid" aria-busy={loading}>
		{#each books as b (b.id)}
			<li>
				<a class="book" href="/read/{b.id}">
					<div class="cover">
						{#if b.has_cover}
							<img src="/api/books/{b.id}/cover" alt="" loading="lazy" decoding="async" />
						{:else}
							<span class="fallback" aria-hidden="true">{b.format.toUpperCase()}</span>
						{/if}
						{#if b.progress_percent}
							<span class="bar" aria-hidden="true"><span style="width:{Math.round(b.progress_percent)}%"></span></span>
						{/if}
					</div>
					<span class="title">{b.title}</span>
					<span class="meta muted">
						{b.author ?? 'Unknown author'}
					</span>
					<span class="meta muted">
						{b.format.toUpperCase()} · {formatBytes(b.size_bytes)}{#if b.has_text_layer === false} · scanned{/if}
					</span>
					<span class="sr-only">
						{#if b.progress_percent}{Math.round(b.progress_percent)}% read{/if}
					</span>
				</a>
				<a class="details" href="/book/{b.id}">Details</a>
			</li>
		{/each}
	</ul>

	{#if books.length < total}
		<p class="more"><button class="btn secondary" disabled={loading} onclick={() => load(true)}>Show more</button></p>
	{/if}
{/if}

<style>
	.head {
		display: flex;
		align-items: baseline;
		gap: 1rem;
		flex-wrap: wrap;
		margin-bottom: 1rem;
	}
	.head h1 {
		margin: 0;
	}
	.head .btn {
		margin-left: auto;
	}
	.empty {
		display: grid;
		gap: 0.5rem;
		justify-items: start;
		max-width: 32rem;
	}
	.grid {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
		gap: 1.5rem 1.25rem;
	}
	.book {
		display: grid;
		gap: 0.2rem;
		color: inherit;
		text-decoration: none;
	}
	.cover {
		position: relative;
		aspect-ratio: 2 / 3;
		border-radius: 6px;
		overflow: hidden;
		background: var(--surface);
		border: 1px solid var(--border);
		box-shadow: 0 1px 2px rgb(0 0 0 / 0.08);
		display: grid;
		place-items: center;
		transition: transform 0.12s ease;
	}
	.book:hover .cover,
	.book:focus-visible .cover {
		transform: translateY(-2px);
	}
	.cover img {
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	.fallback {
		font-family: var(--serif);
		font-size: 1.6rem;
		letter-spacing: 0.1em;
		color: var(--muted);
	}
	.bar {
		position: absolute;
		inset: auto 0 0 0;
		height: 5px;
		background: rgb(0 0 0 / 0.25);
	}
	.bar span {
		display: block;
		height: 100%;
		background: var(--accent);
	}
	.title {
		margin-top: 0.4rem;
		font-family: var(--serif);
		font-weight: 600;
		line-height: 1.25;
		display: -webkit-box;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		-webkit-box-orient: vertical;
		overflow: hidden;
	}
	.meta {
		font-size: 0.85rem;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.filter {
		max-width: 20rem;
		margin-bottom: 1.25rem;
	}
	.filter summary {
		min-height: 36px;
		cursor: pointer;
	}
	.details {
		display: inline-flex;
		align-items: center;
		min-height: 36px;
		font-size: 0.85rem;
	}
	.more {
		text-align: center;
		margin-top: 2rem;
	}
	.link {
		background: none;
		border: 0;
		padding: 0;
		color: var(--accent);
		text-decoration: underline;
		cursor: pointer;
		font: inherit;
	}
</style>
