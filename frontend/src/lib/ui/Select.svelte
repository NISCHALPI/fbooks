<script lang="ts" generics="T extends string">
	// A styled replacement for <select>: a button that opens a listbox of options.
	import type { Component } from 'svelte';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import Check from '@lucide/svelte/icons/check';

	type Option = { value: T; label: string; hint?: string; icon?: Component<{ size?: number }> };

	let {
		value = $bindable(),
		options,
		label,
		prefix = '',
		onchange,
		full = false,
		quiet = false,
		align = 'start'
	}: {
		value: T;
		options: Option[];
		/** The accessible name, e.g. "Sort by". */
		label: string;
		/** Shown before the chosen option, e.g. "Sort:". */
		prefix?: string;
		onchange?: (v: T) => void;
		full?: boolean;
		/** Looks like text until it is pointed at: for one in every row of a list. */
		quiet?: boolean;
		align?: 'start' | 'end';
	} = $props();

	const uid = $props.id();
	let open = $state(false);
	let up = $state(false);
	let active = $state(0);
	let button = $state<HTMLButtonElement>();
	let list = $state<HTMLUListElement>();
	let typed = '';
	let typedAt = 0;

	const chosen = $derived(options.find((o) => o.value === value));

	function show() {
		active = Math.max(0, options.findIndex((o) => o.value === value));
		// Open upwards when there isn't room below (the phone tab bar takes some).
		const r = button?.getBoundingClientRect();
		up = !!r && innerHeight - r.bottom < Math.min(384, options.length * 40 + 24) && r.top > innerHeight - r.bottom;
		open = true;
		queueMicrotask(() => list?.focus());
	}
	function hide(refocus = true) {
		open = false;
		if (refocus) button?.focus();
	}
	function pick(o: Option) {
		hide();
		if (o.value === value) return;
		value = o.value;
		onchange?.(o.value);
	}

	function onButtonKey(e: KeyboardEvent) {
		if (['ArrowDown', 'ArrowUp', 'Enter', ' '].includes(e.key)) {
			e.preventDefault();
			show();
		}
	}
	function onListKey(e: KeyboardEvent) {
		const n = options.length;
		if (e.key === 'ArrowDown') active = (active + 1) % n;
		else if (e.key === 'ArrowUp') active = (active - 1 + n) % n;
		else if (e.key === 'Home') active = 0;
		else if (e.key === 'End') active = n - 1;
		else if (e.key === 'Enter' || e.key === ' ') pick(options[active]);
		else if (e.key === 'Escape') hide();
		else if (e.key === 'Tab') return hide(false);
		else if (e.key.length === 1) {
			// Type-ahead: jump to the first option starting with what was typed.
			const now = Date.now();
			typed = (now - typedAt > 600 ? '' : typed) + e.key.toLowerCase();
			typedAt = now;
			const i = options.findIndex((o) => o.label.toLowerCase().startsWith(typed));
			if (i >= 0) active = i;
		} else return;
		e.preventDefault();
	}

	$effect(() => {
		if (!open) return;
		void active;
		list?.querySelector(`[data-i="${active}"]`)?.scrollIntoView({ block: 'nearest' });
	});
</script>

<svelte:window
	onpointerdown={(e) => {
		if (open && !(e.target as Element).closest(`[data-select="${uid}"]`)) hide(false);
	}}
/>

<div class="select" class:full class:quiet data-select={uid}>
	<button
		bind:this={button}
		type="button"
		class="trigger"
		aria-haspopup="listbox"
		aria-expanded={open}
		aria-controls="{uid}-list"
		aria-label="{label}: {chosen?.label ?? ''}"
		onclick={() => (open ? hide() : show())}
		onkeydown={onButtonKey}
	>
		{#if chosen?.icon}<chosen.icon size={16} />{/if}
		<span class="value">{#if prefix}<span class="prefix">{prefix}</span>{/if}{chosen?.label ?? 'Choose…'}</span>
		<ChevronDown size={16} class="chev" />
	</button>
	{#if open}
		<ul
			bind:this={list}
			id="{uid}-list"
			class="pop"
			class:up
			class:end={align === 'end'}
			role="listbox"
			tabindex="-1"
			aria-label={label}
			aria-activedescendant="{uid}-{active}"
			onkeydown={onListKey}
		>
			{#each options as o, i (o.value)}
				<li
					id="{uid}-{i}"
					data-i={i}
					role="option"
					aria-selected={o.value === value}
					class:active={i === active}
					onpointermove={() => (active = i)}
					onclick={() => pick(o)}
					onkeydown={() => {}}
				>
					{#if o.icon}<o.icon size={16} />{/if}
					<span class="label">{o.label}</span>
					{#if o.hint}<span class="hint">{o.hint}</span>{/if}
					<span class="tick">{#if o.value === value}<Check size={16} strokeWidth={2.5} />{/if}</span>
				</li>
			{/each}
		</ul>
	{/if}
</div>

<style>
	.select {
		position: relative;
		display: inline-block;
		min-width: 0;
	}
	.select.full {
		display: block;
	}
	.trigger {
		display: flex;
		align-items: center;
		gap: var(--space-8);
		width: 100%;
		min-height: 40px;
		padding: 0 var(--space-10) 0 var(--space-12);
		border: 1px solid var(--border-strong);
		border-radius: var(--radius);
		background: var(--surface);
		color: var(--ink);
		font-size: var(--text-14);
		font-weight: 500;
		text-align: left;
		cursor: pointer;
		box-shadow: var(--shadow-1);
		transition:
			border-color 0.15s,
			box-shadow 0.15s,
			background-color 0.15s;
	}
	.trigger:hover {
		border-color: color-mix(in srgb, var(--ink) 25%, var(--border-strong));
	}
	.trigger[aria-expanded='true'] {
		border-color: var(--accent);
		box-shadow: var(--ring);
	}
	.trigger :global(.chev) {
		flex: none;
		margin-left: auto;
		color: var(--muted);
		transition: rotate 0.15s;
	}
	.trigger[aria-expanded='true'] :global(.chev) {
		rotate: 180deg;
	}
	.quiet .trigger {
		min-height: 32px;
		padding: 0 var(--space-6) 0 var(--space-8);
		border-color: transparent;
		background: transparent;
		box-shadow: none;
	}
	.quiet .trigger:hover {
		background: var(--sunken);
	}
	.quiet .trigger[aria-expanded='true'] {
		border-color: var(--accent);
		background: var(--surface);
		box-shadow: var(--ring);
	}
	.value {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.prefix {
		color: var(--muted);
		font-weight: 400;
		margin-right: 0.3em;
	}
	.pop {
		position: absolute;
		z-index: 40;
		top: calc(100% + 6px);
		left: 0;
		min-width: max(100%, 12rem);
		max-width: min(22rem, 90vw);
		max-height: 24rem;
		overflow-y: auto;
		margin: 0;
		padding: var(--space-6);
		list-style: none;
		background: var(--surface);
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		box-shadow: var(--shadow-3);
		outline: none;
		transform-origin: top;
		animation: drop 0.14s cubic-bezier(0.2, 0.8, 0.2, 1);
	}
	.pop.end {
		left: auto;
		right: 0;
	}
	.pop.up {
		top: auto;
		bottom: calc(100% + 6px);
		transform-origin: bottom;
	}
	li {
		display: flex;
		align-items: center;
		gap: var(--space-10);
		min-height: 36px;
		padding: 0 var(--space-10);
		border-radius: var(--radius);
		font-size: var(--text-14);
		color: var(--ink);
		cursor: pointer;
	}
	li :global(svg) {
		flex: none;
		color: var(--muted);
	}
	li.active {
		background: var(--sunken);
	}
	li[aria-selected='true'] {
		font-weight: 600;
	}
	.label {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.hint {
		margin-left: auto;
		font-size: var(--text-13);
		color: var(--muted);
	}
	.tick {
		flex: none;
		width: 16px;
		margin-left: auto;
		color: var(--accent);
	}
	.hint + .tick {
		margin-left: 0;
	}
	.tick :global(svg) {
		color: var(--accent);
	}
	@keyframes drop {
		from {
			opacity: 0;
			scale: 0.97;
			translate: 0 -4px;
		}
	}
</style>
