<script lang="ts">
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

{#snippet branch(parent: string | null)}
	<ul>
		{#each tags.filter((t) => t.parent_id === parent) as t (t.id)}
			<li>
				<a
					href={filterUrl(base, tags, toggled(t.id), q, keep)}
					class:on={selected.includes(t.id)}
					aria-current={selected.includes(t.id) ? 'true' : undefined}
				>
					<span>{t.name}</span><span class="count muted">{t.count}</span>
				</a>
				{#if tags.some((c) => c.parent_id === t.id)}{@render branch(t.id)}{/if}
			</li>
		{/each}
	</ul>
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
<nav aria-label="Tags" data-testid="tag-tree">{@render branch(null)}</nav>

<style>
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	ul ul {
		padding-left: 0.9rem;
	}
	nav a {
		display: flex;
		justify-content: space-between;
		align-items: center;
		gap: 0.5rem;
		min-height: 36px;
		padding: 0.2rem 0.5rem;
		border-radius: 8px;
		color: var(--ink);
		font-size: 0.925rem;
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
		font-size: 0.8rem;
		font-weight: 400;
	}
	.chips {
		display: flex;
		flex-wrap: wrap;
		gap: 0.4rem;
		margin-bottom: 0.6rem;
	}
	.chip {
		padding: 0.25rem 0.7rem;
		border: 1px solid transparent;
		border-radius: 999px;
		background: var(--accent-soft);
		color: var(--accent);
		font-weight: 500;
		text-decoration: none;
		font-size: 0.85rem;
	}
</style>
