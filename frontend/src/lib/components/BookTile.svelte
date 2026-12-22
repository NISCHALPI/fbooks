<script lang="ts">
	// A book in a grid: its cover, title and author, and a line with what it is.
	import type { Snippet } from 'svelte';
	import type { components } from '#lib/api/server-schema.js';
	import BookCover from '#lib/components/BookCover.svelte';
	import { typeLabel } from '#lib/documentTypes.js';
	import { formatBytes } from '#lib/errors.js';
	import { tip } from '#lib/ui/tooltip.js';

	let {
		book: b,
		href,
		linkTestid,
		progress = null,
		note = '',
		onclick,
		corner,
		action
	}: {
		book: components['schemas']['Book'];
		href: string;
		linkTestid?: string;
		progress?: number | null;
		/** Said to screen readers with the title. */
		note?: string;
		onclick?: (e: MouseEvent) => void;
		/** Sits on the cover's lower right corner. */
		corner?: Snippet;
		/** Ends the last line. */
		action?: Snippet;
	} = $props();
</script>

<div class="tile">
	<a {href} data-testid={linkTestid} {onclick} data-sveltekit-preload-code="hover">
		<BookCover
			id={b.id}
			title={b.title}
			author={b.author}
			hasCover={b.has_cover}
			format={b.format}
			type={b.document_type}
			{progress}
		/>
		<span class="title">{b.title}</span>
		<span class="author">{b.author ?? 'Unknown author'}</span>
		{#if note}<span class="sr-only">{note}</span>{/if}
	</a>
	<div class="foot">
		{#if b.document_type}<span class="kind">{typeLabel(b.document_type)}</span>{/if}
		<span class="format" use:tip={formatBytes(b.size_bytes)}>{b.format.toUpperCase()}{#if b.has_text_layer === false}, scanned{/if}</span>
		{#if action}<span class="action">{@render action()}</span>{/if}
	</div>
	{#if corner}<div class="over"><div class="corner">{@render corner()}</div></div>{/if}
</div>

<style>
	/* As tall as the tallest in its row, with the last line at the bottom, so those line up. */
	.tile {
		position: relative;
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		grid-template-rows: 1fr auto;
		height: 100%;
	}
	a {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		align-content: start;
		color: inherit;
		text-decoration: none;
	}
	.tile:hover a :global(.cover) {
		box-shadow: var(--shadow-3);
	}
	.title {
		margin-top: var(--space-12);
		font-family: var(--serif);
		font-weight: 600;
		font-size: var(--text-15);
		line-height: 1.3;
		display: -webkit-box;
		-webkit-line-clamp: 3;
		line-clamp: 3;
		-webkit-box-orient: vertical;
		overflow: hidden;
		overflow-wrap: anywhere;
	}
	a:hover .title {
		color: var(--accent);
	}
	.author {
		margin-top: var(--space-2);
		font-size: var(--text-14);
		color: var(--muted);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.foot {
		display: flex;
		align-items: center;
		gap: var(--space-8);
		min-height: 32px;
		font-size: var(--text-13);
		color: var(--muted);
		white-space: nowrap;
	}
	.kind {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		color: var(--ink);
		font-weight: 500;
	}
	.action {
		margin-left: auto;
	}
	/* The same box as the cover, so what is in the corner stays on it whatever its shape. */
	.over {
		position: absolute;
		inset: 0 0 auto;
		aspect-ratio: 2 / 3;
		pointer-events: none;
	}
	.corner {
		position: absolute;
		right: 0.5rem;
		bottom: 0.625rem;
		pointer-events: auto;
	}
</style>
