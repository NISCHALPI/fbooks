<!--
	Tags drawn as a tree: lines join a tag to the ones under it, and a branch can be closed. What is
	shown for each tag is up to whoever uses it.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import type { Tag } from '#lib/tags.js';

	let { tags, row }: { tags: Tag[]; row: Snippet<[Tag]> } = $props();

	let closed = $state<Record<string, boolean>>({});

	const under = $derived(Map.groupBy(tags, (t) => t.parent_id ?? null));
</script>

{#snippet branch(parent: string | null)}
	<ul>
		{#each under.get(parent) ?? [] as t (t.id)}
			{@const parentOfSome = under.has(t.id)}
			<li>
				<div class="node">
					{#if parentOfSome}
						<button
							type="button"
							class="twist"
							aria-expanded={!closed[t.id]}
							aria-label="Tags under {t.name}"
							onclick={() => (closed[t.id] = !closed[t.id])}
						>
							<ChevronRight size={15} />
						</button>
					{:else}
						<span class="twist" aria-hidden="true"></span>
					{/if}
					<div class="content">{@render row(t)}</div>
				</div>
				{#if parentOfSome && !closed[t.id]}{@render branch(t.id)}{/if}
			</li>
		{/each}
	</ul>
{/snippet}

{@render branch(null)}

<style>
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.node {
		display: flex;
		align-items: flex-start;
		gap: var(--space-2);
	}
	.content {
		flex: 1;
		min-width: 0;
	}
	/* As tall as a one-line row, so the arrow and the line into it sit level with the name. */
	.twist {
		flex: none;
		display: grid;
		place-items: center;
		width: 24px;
		height: 36px;
		padding: 0;
		border: 0;
		background: transparent;
		color: var(--muted);
	}
	button.twist {
		cursor: pointer;
		border-radius: var(--radius-sm);
	}
	button.twist:hover {
		color: var(--ink);
		background: var(--sunken);
	}
	button.twist :global(svg) {
		transition: rotate 0.15s;
	}
	button.twist[aria-expanded='true'] :global(svg) {
		rotate: 90deg;
	}
	/* The lines: down from under a tag's arrow, and across to each tag below it. */
	ul ul {
		margin-left: 11px;
	}
	ul ul > li {
		position: relative;
		padding-left: 14px;
	}
	ul ul > li::before,
	ul ul > li::after {
		content: '';
		position: absolute;
		left: 0;
		border-color: var(--border-strong);
		border-style: solid;
		border-width: 0;
	}
	ul ul > li::before {
		top: 0;
		bottom: 0;
		border-left-width: 1px;
	}
	ul ul > li:last-child::before {
		bottom: auto;
		height: 18px;
	}
	ul ul > li::after {
		top: 18px;
		width: 14px;
		border-top-width: 1px;
	}
</style>
