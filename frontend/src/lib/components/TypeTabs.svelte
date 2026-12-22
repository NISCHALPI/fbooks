<script lang="ts">
	// The kinds of document there are here, with how many of each, as links that filter the page.
	import { TYPES, type TypeCount, type TypeFilter } from '#lib/documentTypes.js';

	let {
		counts,
		current,
		href
	}: { counts: TypeCount[]; current: TypeFilter; href: (type: TypeFilter) => string } = $props();

	const count = (type: string | null) => counts.find((c) => c.document_type === type)?.count ?? 0;
	const all = $derived(counts.reduce((n, c) => n + c.count, 0));
	const tabs = $derived<{ value: TypeFilter; label: string; count: number }[]>([
		{ value: null, label: 'All', count: all },
		// One that is empty but picked (from a link, say) stays, so it can be seen and left.
		...TYPES.map((t) => ({ value: t.value, label: t.plural, count: count(t.value) })).filter(
			(t) => t.count || t.value === current
		),
		...(count(null) || current === 'none' ? [{ value: 'none' as const, label: 'No type', count: count(null) }] : [])
	]);
</script>

<nav class="tabs" aria-label="Type">
	{#each tabs as t (t.value)}
		<a href={href(t.value)} aria-current={t.value === current ? 'page' : undefined} data-sveltekit-noscroll data-sveltekit-replacestate>
			{t.label}<span class="n">{t.count}</span>
		</a>
	{/each}
</nav>

<style>
	.tabs {
		display: flex;
		gap: var(--space-24);
		margin-bottom: var(--space-20);
		border-bottom: 1px solid var(--border);
		overflow-x: auto;
		scrollbar-width: none;
	}
	a {
		position: relative;
		flex: none;
		display: inline-flex;
		align-items: center;
		gap: var(--space-6);
		min-height: 44px;
		color: var(--muted);
		font-size: var(--text-15);
		font-weight: 500;
		text-decoration: none;
		white-space: nowrap;
		transition: color 0.12s;
	}
	a:hover {
		color: var(--ink);
	}
	a:focus-visible {
		outline-offset: -2px;
	}
	a[aria-current] {
		color: var(--ink);
		font-weight: 600;
	}
	a[aria-current]::after {
		content: '';
		position: absolute;
		inset: auto 0 0;
		height: 2px;
		background: var(--accent);
	}
	.n {
		font-size: var(--text-13);
		font-weight: 400;
		color: var(--muted);
	}
</style>
