<script lang="ts">
	import { label, type Tag } from '#lib/tags.js';

	let {
		tags,
		value,
		onchange,
		oncreate,
		disabled = false
	}: {
		tags: Tag[];
		value: string[];
		onchange: (ids: string[]) => void;
		/** Given, the picker offers to create a top-level tag from what was typed. */
		oncreate?: (name: string) => void;
		disabled?: boolean;
	} = $props();

	let q = $state('');
	let open = $state(false);

	const needle = $derived(q.trim().toLowerCase());
	const matches = $derived(
		tags
			.filter((t) => !value.includes(t.id))
			.filter(
				(t) =>
					!needle ||
					label(tags, t.id).toLowerCase().includes(needle) ||
					t.aliases.some((a) => a.toLowerCase().includes(needle))
			)
			.slice(0, 30)
	);
	const canCreate = $derived(
		!!oncreate && !!needle && !tags.some((t) => !t.parent_id && t.name.toLowerCase() === needle)
	);

	function pick(id: string) {
		q = '';
		open = false;
		onchange([...value, id]);
	}
</script>

<div
	class="picker"
	onfocusout={(e) => {
		if (!e.currentTarget.contains(e.relatedTarget as Node | null)) open = false;
	}}
>
	{#if value.length}
		<ul class="chips">
			{#each value as id (id)}
				<li>
					{label(tags, id)}
					<button
						type="button"
						{disabled}
						aria-label="Remove {label(tags, id)}"
						onclick={() => onchange(value.filter((v) => v !== id))}>×</button
					>
				</li>
			{/each}
		</ul>
	{/if}
	<input
		type="search"
		bind:value={q}
		{disabled}
		placeholder="Add a tag…"
		aria-label="Add a tag"
		maxlength="100"
		onfocus={() => (open = true)}
		oninput={() => (open = true)}
		onkeydown={(e) => {
			if (e.key === 'Escape') open = false;
			if (e.key === 'Enter') e.preventDefault();
		}}
	/>
	{#if open && (matches.length || canCreate)}
		<div class="options">
			{#each matches as t (t.id)}
				<button type="button" onmousedown={(e) => e.preventDefault()} onclick={() => pick(t.id)}>
					{label(tags, t.id)}
				</button>
			{/each}
			{#if canCreate}
				<button
					type="button"
					onmousedown={(e) => e.preventDefault()}
					onclick={() => {
						oncreate?.(q.trim());
						q = '';
						open = false;
					}}>Create “{q.trim()}”</button
				>
			{/if}
		</div>
	{/if}
</div>

<style>
	.picker {
		display: grid;
		gap: var(--space-8);
		max-width: 28rem;
	}
	input {
		min-width: 0;
	}
	.chips {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-6);
	}
	.chips li {
		display: flex;
		align-items: center;
		padding-left: var(--space-12);
		border: 1px solid transparent;
		border-radius: 999px;
		background: var(--accent-soft);
		color: var(--accent);
		font-size: var(--text-14);
		font-weight: 500;
	}
	.chips button {
		background: none;
		border: 0;
		color: inherit;
		cursor: pointer;
		font: inherit;
		min-width: 32px;
		min-height: 32px;
	}
	.options {
		display: grid;
		max-height: 14rem;
		overflow-y: auto;
		border: 1px solid var(--border);
		border-radius: var(--radius);
		background: var(--surface);
		box-shadow: var(--shadow-3);
	}
	.options button {
		text-align: left;
		background: none;
		border: 0;
		color: var(--ink);
		font: inherit;
		padding: var(--space-8) var(--space-12);
		min-height: 40px;
		cursor: pointer;
	}
	.options button:hover,
	.options button:focus-visible {
		background: var(--sunken);
	}
</style>
