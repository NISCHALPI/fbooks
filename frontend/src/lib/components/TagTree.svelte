<script lang="ts">
	import TagBranches from '#lib/components/TagBranches.svelte';
	import { filterUrl, label, type Tag } from '#lib/tags.js';

	let {
		tags,
		selected,
		base,
		q = '',
		keep = {}
	}: { tags: Tag[]; selected: string[]; base: string; q?: string; keep?: Record<string, string> } =
		$props();

	const toggled = (id: string) =>
		selected.includes(id) ? selected.filter((s) => s !== id) : [...selected, id];
</script>

{#snippet row(t: Tag)}
	<a
		href={filterUrl(base, tags, toggled(t.id), q, keep)}
		class:on={selected.includes(t.id)}
		aria-current={selected.includes(t.id) ? 'true' : undefined}
	>
		<span>{t.name}</span><span class="count muted">{t.count}</span>
	</a>
{/snippet}

{#if selected.length}
	<div class="chips">
		{#each selected as id (id)}
			<a class="chip" href={filterUrl(base, tags, toggled(id), q, keep)}>
				{label(tags, id)} <span aria-hidden="true">×</span><span class="sr-only">(remove filter)</span>
			</a>
		{/each}
	</div>
{/if}
<nav aria-label="Tags" data-testid="tag-tree"><TagBranches {tags} {row} /></nav>

<style>
	nav a {
		display: flex;
		justify-content: space-between;
		align-items: center;
		gap: var(--space-8);
		min-height: 36px;
		padding: var(--space-4) var(--space-8);
		border-radius: var(--radius);
		color: var(--ink);
		font-size: var(--text-15);
		text-decoration: none;
		overflow-wrap: anywhere;
	}
	nav a:hover {
		background: var(--sunken);
	}
	nav a.on {
		background: var(--accent-soft);
		color: var(--accent);
		font-weight: 600;
	}
	.count {
		flex: none;
		white-space: nowrap;
		font-size: var(--text-13);
		font-weight: 400;
	}
	.chips {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-6);
		margin-bottom: var(--space-10);
	}
	.chip {
		padding: var(--space-4) var(--space-12);
		border: 1px solid transparent;
		border-radius: var(--radius-lg);
		background: var(--accent-soft);
		color: var(--accent);
		font-weight: 500;
		text-decoration: none;
		font-size: var(--text-14);
	}
</style>
