<script lang="ts">
	import { dialogs } from '#lib/ui/overlays.svelte.js';
	import type { Annotation, Annotations } from '#lib/reader/annotations.svelte.js';
	import { HIGHLIGHT_COLORS } from '#lib/reader/types.js';

	let { marks, onjump }: { marks: Annotations; onjump: (locator: string) => void } = $props();

	let editing = $state<string | null>(null);
	let draft = $state('');

	function edit(a: Annotation) {
		editing = a.id;
		draft = a.note ?? '';
	}

	async function save(e: SubmitEvent) {
		e.preventDefault();
		if (!editing) return;
		if (await marks.update(editing, { note: draft.trim() || null })) editing = null;
	}

	async function remove(a: Annotation) {
		if (
			a.note &&
			!(await dialogs.ask({ title: 'Delete this and its note?', body: 'The note can’t be recovered.', confirm: 'Delete', danger: true }))
		)
			return;
		void marks.remove(a.id);
	}

	const where = (a: Annotation) => a.label || `${Math.round(a.percent)}%`;
</script>

{#if marks.items.length === 0}
	<p class="muted">Nothing yet. Bookmark a page with ☆, or select text in an EPUB to highlight it.</p>
{:else}
	<ul>
		{#each marks.items as a (a.id)}
			<li data-testid="mark">
				<button class="jump" onclick={() => onjump(a.locator)}>
					<span class="kind">
						{#if a.kind === 'highlight'}
							<span class="dot" style:background={HIGHLIGHT_COLORS[a.color ?? 'yellow']}></span>Highlight
						{:else}
							★ Bookmark
						{/if}
						<span class="where">{where(a)}</span>
					</span>
					{#if a.quote}<span class="quote">{a.quote}</span>{/if}
				</button>
				{#if editing === a.id}
					<form onsubmit={save}>
						<!-- svelte-ignore a11y_autofocus -->
						<textarea bind:value={draft} rows="3" maxlength="10000" aria-label="Note" autofocus></textarea>
						<div class="actions">
							<button class="btn small">Save note</button>
							<button class="btn secondary small" type="button" onclick={() => (editing = null)}>Cancel</button>
						</div>
					</form>
				{:else}
					{#if a.note}<p class="note">{a.note}</p>{/if}
					<div class="actions">
						<button class="btn secondary small" onclick={() => edit(a)}>{a.note ? 'Edit note' : 'Add note'}</button>
						<button class="btn secondary small" onclick={() => remove(a)}>Delete</button>
					</div>
				{/if}
			</li>
		{/each}
	</ul>
{/if}

<style>
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-12);
	}
	li {
		border: 1px solid var(--line);
		border-radius: var(--radius);
		padding: var(--space-8);
		display: grid;
		gap: var(--space-8);
	}
	.jump {
		display: grid;
		gap: var(--space-6);
		text-align: left;
		background: none;
		border: 0;
		border-radius: var(--radius-sm);
		padding: var(--space-4);
		min-height: 44px;
		align-content: center;
		color: inherit;
		font: inherit;
		cursor: pointer;
	}
	.jump:hover {
		background: var(--line);
	}
	.kind {
		display: flex;
		align-items: center;
		gap: var(--space-6);
		font-size: var(--text-13);
	}
	.where {
		margin-left: auto;
		opacity: 0.75;
	}
	.dot {
		width: 0.8rem;
		height: 0.8rem;
		border-radius: 50%;
	}
	.quote {
		font-family: var(--serif);
		display: -webkit-box;
		-webkit-line-clamp: 4;
		line-clamp: 4;
		-webkit-box-orient: vertical;
		overflow: hidden;
		overflow-wrap: anywhere;
	}
	.note {
		margin: 0;
		padding: 0 var(--space-4);
		font-size: var(--text-14);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	textarea {
		width: 100%;
		box-sizing: border-box;
		font: inherit;
		color: inherit;
		background: transparent;
		border: 1px solid var(--line);
		border-radius: var(--radius);
		padding: var(--space-8);
		resize: vertical;
	}
	form {
		display: grid;
		gap: var(--space-8);
	}
	.actions {
		display: flex;
		gap: var(--space-8);
	}
	.small {
		min-height: 36px;
		padding: var(--space-4) var(--space-12);
		font-size: var(--text-14);
	}
</style>
