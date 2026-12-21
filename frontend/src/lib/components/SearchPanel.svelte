<script lang="ts">
	import type { BookSearch } from '#lib/reader/search.svelte.js';
	import type { ReaderEngine, SearchHit } from '#lib/reader/types.js';

	let {
		search,
		engine,
		scanned,
		onjump,
		onclose
	}: {
		search: BookSearch;
		engine: ReaderEngine | null;
		scanned: boolean;
		onjump: (hit: SearchHit) => void;
		onclose: () => void;
	} = $props();
</script>

<h2>Search this book</h2>
{#if scanned}
	<p class="muted">
		This PDF is a scan: its pages are pictures with no text in them, so it can’t be searched.
		Bookmarks and notes still work.
	</p>
{:else}
	<!-- Focused by hand: `autofocus` is ignored while something else (the PDF) has focus. -->
	<input
		{@attach (el) => el.focus()}
		type="search"
		aria-label="Search this book"
		placeholder="Word or phrase"
		value={search.query}
		maxlength="200"
		oninput={(e) => search.set(e.currentTarget.value, engine)}
		onkeydown={(e) => {
			if (e.key === 'Escape') onclose();
		}}
	/>
	<p class="status" role="status">
		{#if search.query.trim().length < 2}
			&nbsp;
		{:else if search.running}
			Searching…{#if search.hits.length} {search.hits.length} so far{/if}
		{:else if search.hits.length === 0}
			No results.
		{:else if search.capped}
			{search.hits.length}+ results. Try a longer phrase to narrow it down.
		{:else}
			{search.hits.length} {search.hits.length === 1 ? 'result' : 'results'}
		{/if}
	</p>
	<ul>
		{#each search.hits as hit, i (i)}
			<li>
				<button onclick={() => onjump(hit)} data-testid="hit">
					{#if hit.label}<span class="where">{hit.label}</span>{/if}
					<span class="text">{hit.before}<mark>{hit.match}</mark>{hit.after}</span>
				</button>
			</li>
		{/each}
	</ul>
{/if}

<style>
	input {
		width: 100%;
		box-sizing: border-box;
		min-height: 44px;
		font: inherit;
		color: inherit;
		background: transparent;
		border: 1px solid var(--line);
		border-radius: var(--radius);
		padding: var(--space-8);
	}
	.status {
		margin: var(--space-10) 0;
		font-size: var(--text-14);
		opacity: 0.8;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-4);
	}
	button {
		display: grid;
		gap: var(--space-4);
		width: 100%;
		text-align: left;
		background: none;
		border: 0;
		border-radius: var(--radius);
		padding: var(--space-8);
		min-height: 44px;
		color: inherit;
		font: inherit;
		cursor: pointer;
	}
	button:hover {
		background: var(--line);
	}
	.where {
		font-size: var(--text-12);
		opacity: 0.7;
	}
	.text {
		font-size: var(--text-14);
		overflow-wrap: anywhere;
	}
	mark {
		background: color-mix(in srgb, #f5c400 40%, transparent);
		color: inherit;
		border-radius: 3px;
	}
</style>
