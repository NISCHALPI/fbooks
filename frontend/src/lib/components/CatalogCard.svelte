<script lang="ts">
	import { tip } from '#lib/ui/tooltip.js';
	import type { components } from '#lib/api/server-schema.js';
	import BookCover from '#lib/components/BookCover.svelte';
	import Check from '@lucide/svelte/icons/check';
	import Plus from '@lucide/svelte/icons/plus';
	import LoaderCircle from '@lucide/svelte/icons/loader-circle';

	type Item = components['schemas']['CatalogItem'];

	let {
		item,
		owned,
		adding = false,
		testid,
		onopen,
		onadd
	}: {
		item: Item;
		owned: boolean;
		adding?: boolean;
		testid: string;
		onopen: (item: Item) => void;
		onadd: (item: Item) => void;
	} = $props();

	function open(e: MouseEvent) {
		// A plain click previews; ctrl/cmd/middle-click still opens the details page.
		if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
		e.preventDefault();
		onopen(item);
	}
</script>

<div class="card-wrap group">
	<a class="book" href="/book/{item.book.id}" data-testid={testid} onclick={open}>
		<div class="cover transition-transform duration-200 group-hover:-translate-y-1">
			<BookCover id={item.book.id} title={item.book.title} author={item.book.author} hasCover={item.book.has_cover} format={item.book.format} />
		</div>
		<span class="title">{item.book.title}</span>
		<span class="meta">{item.book.author ?? 'Unknown author'}</span>
		{#if owned}<span class="sr-only">In your library</span>{/if}
	</a>
	{#if owned}
		<span class="add done" use:tip={'In your library'}><Check size={15} strokeWidth={3} /></span>
	{:else}
		<button
			class="add"
			class:busy={adding}
			disabled={adding}
			onclick={() => onadd(item)}
			aria-label="Add {item.book.title} to my library"
			use:tip={'Add to my library'}
		>
			{#if adding}<LoaderCircle size={16} class="animate-spin" />{:else}<Plus size={17} strokeWidth={2.5} />{/if}
		</button>
	{/if}
</div>

<style>
	.card-wrap {
		position: relative;
	}
	.book {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		color: inherit;
		text-decoration: none;
	}
	.title {
		margin-top: var(--space-12);
		font-family: var(--serif);
		font-weight: 600;
		font-size: var(--text-15);
		line-height: 1.3;
		display: -webkit-box;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		-webkit-box-orient: vertical;
		overflow: hidden;
		overflow-wrap: anywhere;
	}
	.meta {
		margin-top: var(--space-2);
		font-size: var(--text-14);
		color: var(--muted);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	/* Sits on the cover's top-right corner; the cover lifts on hover, so the button follows. */
	.add {
		position: absolute;
		top: 0.45rem;
		right: 0.45rem;
		display: grid;
		place-items: center;
		width: 30px;
		height: 30px;
		border-radius: 50%;
		border: 0;
		padding: 0;
		background: var(--surface);
		color: var(--ink);
		box-shadow: 0 2px 8px rgb(0 0 0 / 0.28);
		cursor: pointer;
		transition:
			translate 0.2s,
			opacity 0.15s,
			background-color 0.15s,
			color 0.15s,
			scale 0.15s;
	}
	.group:hover .add {
		translate: 0 -0.25rem;
	}
	.add:not(.done):hover {
		background: var(--accent);
		color: var(--accent-ink);
	}
	.add:active {
		scale: 0.92;
	}
	.add.done {
		width: 24px;
		height: 24px;
		top: 0.5rem;
		right: 0.5rem;
		background: var(--accent);
		color: var(--accent-ink);
		cursor: default;
		animation: pop 0.25s ease-out;
	}
	/* On a mouse, the add button appears with the hover; on touch it is always there. */
	@media (hover: hover) {
		.add:not(.done, .busy) {
			opacity: 0;
		}
		.group:hover .add,
		.add:focus-visible {
			opacity: 1;
		}
	}
	@keyframes pop {
		from {
			scale: 0.4;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.add.done {
			animation: none;
		}
	}
</style>
