<!--
	A row of books that scrolls sideways. An edge fades while there is more past it, and a mouse gets
	arrows. Swiping, trackpads and tabbing through the books work as in any scrolling box.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import ChevronLeft from '@lucide/svelte/icons/chevron-left';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';

	let { children, wide = false }: { children: Snippet; /** For cards rather than covers. */ wide?: boolean } = $props();

	let row = $state<HTMLUListElement>();
	let left = $state(false);
	let right = $state(false);

	function measure() {
		if (!row) return;
		// A pixel of slack: positions can be fractions when the page is zoomed.
		left = row.scrollLeft > 1;
		right = row.scrollLeft + row.clientWidth < row.scrollWidth - 1;
	}

	$effect(() => {
		if (!row) return;
		const resized = new ResizeObserver(measure);
		resized.observe(row);
		// Books arriving change how far it scrolls without changing its size.
		const changed = new MutationObserver(measure);
		changed.observe(row, { childList: true });
		measure();
		return () => {
			resized.disconnect();
			changed.disconnect();
		};
	});

	const move = (by: 1 | -1) => row?.scrollBy({ left: by * row.clientWidth * 0.8 });
</script>

<div class="scroll-row">
	<ul bind:this={row} onscroll={measure} class:left class:right class:wide>
		{@render children()}
	</ul>
	{#if left}
		<button type="button" class="arrow back" aria-label="Scroll back" onclick={() => move(-1)}><ChevronLeft size={20} /></button>
	{/if}
	{#if right}
		<button type="button" class="arrow on" aria-label="Scroll on" onclick={() => move(1)}><ChevronRight size={20} /></button>
	{/if}
</div>

<style>
	.scroll-row {
		position: relative;
		margin: 0 calc(-1 * var(--space-16));
		min-width: 0;
	}
	ul {
		--fade-left: #000;
		--fade-right: #000;
		/* Holds text kept for screen readers, which would otherwise widen the page. */
		position: relative;
		list-style: none;
		margin: 0;
		padding: var(--space-8) var(--space-16) var(--space-16);
		display: grid;
		grid-auto-flow: column;
		grid-auto-columns: clamp(118px, 30vw, 145px);
		gap: var(--space-20);
		overflow-x: auto;
		scroll-behavior: smooth;
		scroll-snap-type: x proximity;
		scroll-padding-inline: 1rem;
		scrollbar-width: none;
		mask-image: linear-gradient(to right, var(--fade-left), #000 3rem, #000 calc(100% - 3rem), var(--fade-right));
	}
	ul.wide {
		grid-auto-columns: min(19rem, 82vw);
		gap: var(--space-12);
		padding-block: var(--space-2);
	}
	ul.left {
		--fade-left: transparent;
	}
	ul.right {
		--fade-right: transparent;
	}
	ul::-webkit-scrollbar {
		display: none;
	}
	ul > :global(li) {
		min-width: 0;
		scroll-snap-align: start;
	}
	.arrow {
		position: absolute;
		/* About the middle of the covers, above the titles. */
		top: 40%;
		translate: 0 -50%;
		display: none;
		place-items: center;
		width: 38px;
		height: 38px;
		padding: 0;
		border-radius: 50%;
		border: 1px solid var(--border-strong);
		background: var(--surface);
		color: var(--ink);
		box-shadow: var(--shadow-2);
		cursor: pointer;
	}
	.arrow:hover {
		background: var(--sunken);
	}
	.back {
		left: 0.25rem;
	}
	.on {
		right: 0.25rem;
	}
	@media (hover: hover) {
		.arrow {
			display: grid;
		}
	}
</style>
