<script lang="ts" module>
	import type { Component, Snippet } from 'svelte';

	export type MenuItem =
		| {
				label: string;
				icon?: Component<{ size?: number }>;
				onselect: () => void;
				danger?: boolean;
				/** Shows a check, for radio-like choices such as the theme. */
				checked?: boolean;
				hint?: string;
		  }
		| { separator: true }
		| { heading: string };
</script>

<script lang="ts">
	import Check from '@lucide/svelte/icons/check';

	let {
		items,
		label,
		trigger,
		align = 'start',
		placement = 'below',
		header
	}: {
		items: MenuItem[];
		label: string;
		/** Renders the opening button; spread `props` onto it. */
		trigger: Snippet<[Record<string, unknown>]>;
		align?: 'start' | 'end';
		placement?: 'below' | 'above';
		header?: Snippet;
	} = $props();

	const uid = $props.id();
	let open = $state(false);
	let active = $state(-1);
	let wrap = $state<HTMLDivElement>();
	let pop = $state<HTMLDivElement>();

	const actions = $derived(
		items.flatMap((it, i) => ('onselect' in it ? [{ it, i }] : []))
	);

	function triggerEl() {
		return wrap?.querySelector<HTMLElement>('[aria-haspopup="menu"]');
	}
	function show(at = 0) {
		open = true;
		active = at;
		queueMicrotask(() => pop?.focus());
	}
	function hide(refocus = true) {
		open = false;
		if (refocus) triggerEl()?.focus();
	}
	function run(i: number) {
		const it = items[i];
		if (!('onselect' in it)) return;
		hide();
		it.onselect();
	}
	function onKey(e: KeyboardEvent) {
		const n = actions.length;
		const pos = actions.findIndex((a) => a.i === active);
		if (e.key === 'ArrowDown') active = actions[(pos + 1) % n].i;
		else if (e.key === 'ArrowUp') active = actions[(pos - 1 + n) % n].i;
		else if (e.key === 'Home') active = actions[0].i;
		else if (e.key === 'End') active = actions[n - 1].i;
		else if (e.key === 'Enter' || e.key === ' ') run(active);
		else if (e.key === 'Escape') hide();
		else if (e.key === 'Tab') return hide(false);
		else return;
		e.preventDefault();
	}

	const triggerProps = $derived({
		'aria-haspopup': 'menu',
		'aria-expanded': open,
		'aria-controls': `${uid}-menu`,
		onclick: () => (open ? hide() : show(actions[0]?.i ?? -1)),
		onkeydown: (e: KeyboardEvent) => {
			if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
				e.preventDefault();
				show(e.key === 'ArrowDown' ? actions[0]?.i : actions.at(-1)?.i);
			}
		}
	});
</script>

<svelte:window
	onpointerdown={(e) => {
		if (open && !wrap?.contains(e.target as Node)) hide(false);
	}}
/>

<div class="menu-wrap" bind:this={wrap}>
	{@render trigger(triggerProps)}
	{#if open}
		<div
			bind:this={pop}
			id="{uid}-menu"
			class="pop"
			class:end={align === 'end'}
			class:above={placement === 'above'}
			role="menu"
			tabindex="-1"
			aria-label={label}
			aria-activedescendant={active >= 0 ? `${uid}-${active}` : undefined}
			onkeydown={onKey}
		>
			{#if header}<div class="header" role="presentation">{@render header()}</div>{/if}
			{#each items as it, i (i)}
				{#if 'separator' in it}
					<div class="sep" role="separator"></div>
				{:else if 'heading' in it}
					<div class="heading" role="presentation">{it.heading}</div>
				{:else}
					<div
						id="{uid}-{i}"
						class="item"
						class:active={i === active}
						class:danger={it.danger}
						role={it.checked === undefined ? 'menuitem' : 'menuitemradio'}
						aria-checked={it.checked}
						tabindex="-1"
						onpointermove={() => (active = i)}
						onclick={() => run(i)}
						onkeydown={() => {}}
					>
						{#if it.icon}<it.icon size={16} />{/if}
						<span class="label">{it.label}</span>
						{#if it.hint}<kbd>{it.hint}</kbd>{/if}
						{#if it.checked}<Check size={16} strokeWidth={2.5} class="tick" />{/if}
					</div>
				{/if}
			{/each}
		</div>
	{/if}
</div>

<style>
	.menu-wrap {
		position: relative;
		display: inline-block;
	}
	.pop {
		position: absolute;
		z-index: 40;
		top: calc(100% + 6px);
		left: 0;
		min-width: 13rem;
		padding: var(--space-6);
		background: var(--surface);
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		box-shadow: var(--shadow-3);
		outline: none;
		transform-origin: top left;
		animation: drop 0.14s cubic-bezier(0.2, 0.8, 0.2, 1);
	}
	.pop.end {
		left: auto;
		right: 0;
		transform-origin: top right;
	}
	.pop.above {
		top: auto;
		bottom: calc(100% + 6px);
		transform-origin: bottom left;
	}
	.header {
		padding: var(--space-8) var(--space-10) var(--space-10);
		margin-bottom: var(--space-6);
		border-bottom: 1px solid var(--border);
	}
	.heading {
		padding: var(--space-8) var(--space-10) var(--space-4);
		font-size: var(--text-12);
		font-weight: 600;
		color: var(--muted);
	}
	.sep {
		height: 1px;
		margin: var(--space-6) var(--space-4);
		background: var(--border);
	}
	.item {
		display: flex;
		align-items: center;
		gap: var(--space-10);
		min-height: 36px;
		padding: 0 var(--space-10);
		border-radius: var(--radius);
		font-size: var(--text-14);
		color: var(--ink);
		cursor: pointer;
		white-space: nowrap;
	}
	.item :global(svg) {
		flex: none;
		color: var(--muted);
	}
	.item.active {
		background: var(--sunken);
	}
	.item.danger,
	.item.danger :global(svg) {
		color: var(--danger);
	}
	.item.danger.active {
		background: color-mix(in srgb, var(--danger) 9%, transparent);
	}
	.label {
		flex: 1;
	}
	.item :global(.tick) {
		color: var(--accent);
	}
	kbd {
		font: inherit;
		font-size: var(--text-11);
		color: var(--muted);
		padding: 0.05rem var(--space-6);
		border: 1px solid var(--border);
		border-radius: var(--radius-xs);
		background: var(--sunken);
	}
	@keyframes drop {
		from {
			opacity: 0;
			scale: 0.97;
		}
	}
</style>
