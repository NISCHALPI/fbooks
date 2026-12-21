<script lang="ts">
	import CircleAlert from '@lucide/svelte/icons/circle-alert';
	import Select from '#lib/ui/Select.svelte';
	import { tip } from '#lib/ui/tooltip.js';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Tags from '@lucide/svelte/icons/tags';
	import TagBranches from '#lib/components/TagBranches.svelte';
	import { dialogs } from '#lib/ui/overlays.svelte.js';
	import { server } from '#lib/api/client.js';
	import { errorCode } from '#lib/errors.js';
	import { label, loadTags, type Scope, type Tag } from '#lib/tags.js';
	import { onMount } from 'svelte';

	let { scope }: { scope: Scope } = $props();

	let tags = $state.raw<Tag[]>([]);
	let loaded = $state(false);
	let error = $state('');
	// Where the last error belongs: the page, the new-tag form, or the tag being edited.
	let errorAt = $state<'top' | 'create' | 'edit'>('top');
	let busy = $state(false);
	let name = $state('');
	let parent = $state('');
	let editing = $state<string | null>(null);
	let form = $state({ name: '', parent: '', aliases: '', into: '' });

	const messages: Record<string, string> = {
		name_taken: 'There is already a tag with that name in that place. Rename one first.',
		too_deep: 'Tags can be nested at most four levels deep.',
		cycle: 'A tag can’t go inside itself or one of its own sub-tags.',
		tag_in_use: 'Books still use this tag, possibly ones that are private or awaiting review and so aren’t counted here. Merge it into another tag instead.',
		too_many_tags: 'You’ve reached the maximum number of tags.',
		tag_not_found: 'That tag no longer exists.'
	};

	const ordered = $derived.by(() => {
		const out: { tag: Tag; depth: number }[] = [];
		const walk = (p: string | null, depth: number) => {
			for (const t of tags.filter((t) => t.parent_id === p)) {
				out.push({ tag: t, depth });
				walk(t.id, depth + 1);
			}
		};
		walk(null, 0);
		return out;
	});

	async function refresh() {
		tags = await loadTags(scope);
		loaded = true;
	}
	onMount(() => {
		refresh().catch(() => (error = 'Couldn’t load tags.'));
	});

	async function run(
		call: () => Promise<{ error?: unknown; response: Response }>,
		at: 'top' | 'create' | 'edit' = 'top'
	) {
		busy = true;
		error = '';
		errorAt = at;
		try {
			const res = await call();
			if (!res.response.ok) {
				error = messages[errorCode(res.error)] ?? 'That didn’t work. Check the values and try again.';
				return false;
			}
			await refresh();
			return true;
		} catch {
			error = 'Couldn’t reach the server. Try again.';
			return false;
		} finally {
			busy = false;
		}
	}

	async function create(e: SubmitEvent) {
		e.preventDefault();
		if (busy) return; // Enter in the field still submits while the button shows its spinner
		const body = { scope, name: name.trim(), parent_id: parent || null };
		if (await run(() => server.POST('/api/tags', { body }), 'create')) name = '';
	}

	function edit(t: Tag) {
		editing = t.id;
		error = '';
		form = { name: t.name, parent: t.parent_id ?? '', aliases: t.aliases.join(', '), into: '' };
	}

	async function save(e: SubmitEvent, t: Tag) {
		e.preventDefault();
		if (busy) return;
		const body = {
			name: form.name.trim(),
			parent_id: form.parent || null,
			aliases: form.aliases
				.split(',')
				.map((a) => a.trim())
				.filter(Boolean)
		};
		const params = { path: { id: t.id } };
		if (await run(() => server.PATCH('/api/tags/{id}', { params, body }), 'edit')) editing = null;
	}

	async function merge(t: Tag) {
		const into = form.into;
		if (!into) return;
		const ok = await dialogs.ask({
			title: `Merge “${t.name}” into “${label(tags, into)}”?`,
			body: `Books tagged “${t.name}” move to “${label(tags, into)}”, and “${t.name}” becomes one of its other names. This can’t be undone.`,
			confirm: 'Merge tags',
			danger: true
		});
		if (!ok) return;
		const params = { path: { id: t.id } };
		if (await run(() => server.POST('/api/tags/{id}/merge', { params, body: { into } })))
			editing = null;
	}

	async function remove(t: Tag) {
		const ok = await dialogs.ask({
			title: `Delete the tag “${t.name}”?`,
			body: 'Its sub-tags move up a level. No books are deleted.',
			confirm: 'Delete tag',
			danger: true
		});
		if (!ok) return;
		const params = { path: { id: t.id } };
		if (await run(() => server.DELETE('/api/tags/{id}', { params }))) editing = null;
	}

	/** Where a tag can go: the top level, or under any tag but `except`. */
	function places(except?: string) {
		return [
			{ value: '', label: 'Top level' },
			...ordered.filter(({ tag }) => tag.id !== except).map(({ tag }) => ({ value: tag.id, label: label(tags, tag.id) }))
		];
	}
</script>

{#if error && errorAt === 'top'}<p class="alert" role="alert">{error}</p>{/if}

<form class="new" onsubmit={create}>
	<input
		bind:value={name}
		oninput={() => errorAt === 'create' && (error = '')}
		placeholder="New tag"
		aria-label="New tag name"
		required
		maxlength="100"
		aria-invalid={error && errorAt === 'create' ? 'true' : undefined}
		aria-describedby={error && errorAt === 'create' ? 'new-tag-error' : undefined}
	/>
	<Select bind:value={parent} options={places()} label="New tag goes under" />
	<button class="btn" aria-busy={busy}>Add tag</button>
	{#if error && errorAt === 'create'}
		<p class="field-error w-full" id="new-tag-error" role="alert"><CircleAlert size={14} /> {error}</p>
	{/if}
</form>

{#snippet row(t: Tag)}
	{#if editing === t.id}
		<form class="card edit" onsubmit={(e) => save(e, t)}>
			<label>Name <input bind:value={form.name} required maxlength="100" aria-invalid={error && errorAt === 'edit' ? 'true' : undefined} /></label>
			{#if error && errorAt === 'edit'}<p class="field-error" role="alert"><CircleAlert size={14} /> {error}</p>{/if}
			<div class="field">
				<span>Inside</span>
				<Select bind:value={form.parent} options={places(t.id)} label="Inside" full />
			</div>
			<label>
				Other names it can be found by, separated by commas
				<input bind:value={form.aliases} />
			</label>
			<div class="actions">
				<button class="btn" disabled={busy}>Save</button>
				<button type="button" class="btn secondary" onclick={() => (editing = null)}>Cancel</button>
				<button type="button" class="btn secondary danger" disabled={busy} onclick={() => remove(t)}>Delete</button>
			</div>
			<div class="field">
				<span>Or merge it into another tag</span>
				<Select bind:value={form.into} options={[{ value: '', label: 'Choose a tag…' }, ...places(t.id).slice(1)]} label="Merge into" full />
			</div>
			<div><button type="button" class="btn secondary" disabled={busy || !form.into} onclick={() => merge(t)}>Merge</button></div>
		</form>
	{:else}
		<div class="row" data-testid="tag-row">
			<span class="name">
				{t.name}
				<span class="count" use:tip={`${t.count} ${t.count === 1 ? 'book' : 'books'}`}>{t.count}<span class="sr-only"> {t.count === 1 ? 'book' : 'books'}</span></span>
				{#if t.aliases.length}<span class="muted small">also {t.aliases.join(', ')}</span>{/if}
			</span>
			<button class="btn ghost small" onclick={() => edit(t)}>Edit<span class="sr-only"> {t.name}</span></button>
		</div>
	{/if}
{/snippet}

{#if loaded && !tags.length}
	<EmptyState icon={Tags} title="No tags yet" compact>
		{scope === 'catalog' ? 'Add the first one above. Every catalog book needs a tag.' : 'Add one above to sort your books your own way.'}
	</EmptyState>
{/if}

{#if tags.length}
	<div class="card tree"><TagBranches {tags} {row} /></div>
{/if}

<style>
	.new {
		display: flex;
		gap: var(--space-8);
		flex-wrap: wrap;
		margin-bottom: var(--space-16);
	}
	input {
		min-width: 0;
		max-width: 100%;
	}
	.new input {
		flex: 2 1 14rem;
		width: auto;
	}
	.new :global(.select) {
		flex: 1 1 10rem;
	}
	.field {
		display: grid;
		gap: var(--space-6);
		font-size: var(--text-14);
		font-weight: 500;
		color: var(--muted);
	}
	/* Edit sits right beside the name. */
	.row {
		display: flex;
		align-items: center;
		gap: var(--space-8);
		min-height: 36px;
	}
	.name {
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.row button {
		color: var(--accent);
	}
	.tree {
		padding: var(--space-8) var(--space-12);
	}
	.count {
		display: inline-block;
		min-width: 1.5rem;
		margin-left: var(--space-6);
		padding: 0 var(--space-6);
		border-radius: 999px;
		background: var(--sunken);
		color: var(--muted);
		font-size: var(--text-12);
		font-weight: 500;
		text-align: center;
		font-variant-numeric: tabular-nums;
	}
	.small {
		font-size: var(--text-13);
	}
	.edit {
		display: grid;
		gap: var(--space-12);
		max-width: 28rem;
		margin-block: var(--space-6);
	}
	.edit label {
		display: grid;
		gap: var(--space-6);
		min-width: 0;
	}
	.actions {
		display: flex;
		gap: var(--space-8);
		flex-wrap: wrap;
	}
	.danger {
		color: var(--danger);
	}
</style>
