<script lang="ts">
	import { tip } from '#lib/ui/tooltip.js';
	import type { components } from '#lib/api/server-schema.js';
	import BookTile from '#lib/components/BookTile.svelte';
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

<BookTile book={item.book} href="/book/{item.book.id}" linkTestid={testid} note={owned ? 'In your library' : ''} onclick={open}>
	{#snippet corner()}
		{#if owned}
			<span class="cover-badge done" use:tip={'In your library'}><Check size={15} strokeWidth={3} /></span>
		{:else}
			<button
				class="add"
				disabled={adding}
				onclick={() => onadd(item)}
				aria-label="Add {item.book.title} to my library"
				use:tip={'Add to my library'}
			>
				{#if adding}<LoaderCircle size={17} class="animate-spin" />{:else}<Plus size={18} strokeWidth={2.4} />{/if}
			</button>
		{/if}
	{/snippet}
</BookTile>

<style>
	.add {
		display: grid;
		place-items: center;
		width: 32px;
		height: 32px;
		border-radius: 50%;
		border: 0;
		padding: 0;
		background: var(--surface);
		color: var(--ink);
		box-shadow:
			0 0 0 1px var(--border-strong),
			0 2px 6px rgb(0 0 0 / 0.2);
		cursor: pointer;
		transition:
			background-color 0.15s,
			color 0.15s;
	}
	.add:hover:not(:disabled) {
		background: var(--accent);
		color: var(--accent-ink);
	}
	.done {
		animation: pop 0.2s ease-out;
	}
	@keyframes pop {
		from {
			scale: 0.5;
		}
	}
</style>
