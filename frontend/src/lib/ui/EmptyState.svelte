<script lang="ts">
	// What a page shows when there's nothing to list, or the list couldn't load: one icon, one
	// sentence of what to do next, and at most a couple of actions.
	import type { Component, Snippet } from 'svelte';

	let {
		icon: Icon,
		title,
		tone = 'neutral',
		compact = false,
		children,
		actions
	}: {
		icon: Component<{ size?: number; strokeWidth?: number }>;
		title: string;
		tone?: 'neutral' | 'error';
		compact?: boolean;
		children?: Snippet;
		actions?: Snippet;
	} = $props();
</script>

<div class="empty-state" class:compact class:error={tone === 'error'} role={tone === 'error' ? 'alert' : undefined}>
	<div class="badge" aria-hidden="true"><Icon size={compact ? 20 : 26} strokeWidth={1.6} /></div>
	<h2>{title}</h2>
	{#if children}<p>{@render children()}</p>{/if}
	{#if actions}<div class="actions">{@render actions()}</div>{/if}
</div>

<style>
	.empty-state {
		display: grid;
		justify-items: center;
		text-align: center;
		padding: 3.5rem var(--space-24);
		border-radius: var(--radius-xl);
		background:
			radial-gradient(60% 80% at 50% 0%, color-mix(in srgb, var(--accent) 7%, transparent), transparent 70%),
			var(--surface);
		border: 1px solid var(--border);
		box-shadow: var(--shadow-1);
	}
	.empty-state.compact {
		padding: var(--space-32) var(--space-20);
		background: transparent;
		border-style: dashed;
		box-shadow: none;
	}
	.badge {
		display: grid;
		place-items: center;
		width: 3.5rem;
		height: 3.5rem;
		margin-bottom: var(--space-16);
		border-radius: var(--radius-xl);
		background: var(--accent-soft);
		color: var(--accent);
		box-shadow:
			0 0 0 6px color-mix(in srgb, var(--accent-soft) 45%, transparent),
			var(--shadow-1);
		rotate: -4deg;
	}
	.compact .badge {
		width: 2.6rem;
		height: 2.6rem;
		margin-bottom: var(--space-12);
		border-radius: var(--radius-lg);
		box-shadow: none;
	}
	.error .badge {
		background: color-mix(in srgb, var(--danger) 12%, transparent);
		color: var(--danger);
		box-shadow: none;
	}
	h2 {
		margin: 0;
		font-size: var(--text-20);
	}
	.compact h2 {
		font-size: var(--text-16);
	}
	p {
		margin: var(--space-6) 0 0;
		max-width: 42ch;
		color: var(--muted);
		line-height: 1.55;
	}
	.compact p {
		font-size: var(--text-14);
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		justify-content: center;
		gap: var(--space-8);
		margin-top: var(--space-20);
	}
</style>
