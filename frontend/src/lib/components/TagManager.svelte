<script lang="ts">
	import { api } from '#lib/api/client.js';
	import { label, loadTags, type Scope, type Tag } from '#lib/tags.js';
	import { onMount } from 'svelte';

	let { scope }: { scope: Scope } = $props();

	let tags = $state.raw<Tag[]>([]);
	let error = $state('');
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
	}
	onMount(() => {
		refresh().catch(() => (error = 'Couldn’t load tags.'));
	});

	async function run(call: () => Promise<{ error?: unknown; response: Response }>) {
		busy = true;
		error = '';
		try {
			const res = await call();
			if (!res.response.ok) {
				const code = (res.error as { detail?: { code?: string } } | undefined)?.detail?.code;
				error = messages[code ?? ''] ?? 'That didn’t work. Check the values and try again.';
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
		const body = { scope, name: name.trim(), parent_id: parent || null };
		if (await run(() => api.POST('/api/tags', { body }))) name = '';
	}

	function edit(t: Tag) {
		editing = t.id;
		error = '';
		form = { name: t.name, parent: t.parent_id ?? '', aliases: t.aliases.join(', '), into: '' };
	}

	async function save(e: SubmitEvent, t: Tag) {
		e.preventDefault();
		const body = {
			name: form.name.trim(),
			parent_id: form.parent || null,
			aliases: form.aliases
				.split(',')
				.map((a) => a.trim())
				.filter(Boolean)
		};
		const params = { path: { tag_id: t.id } };
		if (await run(() => api.PATCH('/api/tags/{tag_id}', { params, body }))) editing = null;
	}

	async function merge(t: Tag) {
		const into = form.into;
		if (!into || !confirm(`Merge “${t.name}” into “${label(tags, into)}”? This can’t be undone.`))
			return;
		const params = { path: { tag_id: t.id } };
		if (await run(() => api.POST('/api/tags/{tag_id}/merge', { params, body: { into } })))
			editing = null;
	}

	async function remove(t: Tag) {
		if (!confirm(`Delete “${t.name}”? Its sub-tags move up a level. No books are deleted.`)) return;
		const params = { path: { tag_id: t.id } };
		if (await run(() => api.DELETE('/api/tags/{tag_id}', { params }))) editing = null;
	}
</script>

{#if error}<p class="alert" role="alert">{error}</p>{/if}

<form class="new" onsubmit={create}>
	<input bind:value={name} placeholder="New tag" aria-label="New tag name" required maxlength="100" />
	<select bind:value={parent} aria-label="New tag goes under">
		<option value="">Top level</option>
		{#each ordered as { tag } (tag.id)}
			<option value={tag.id}>{label(tags, tag.id)}</option>
		{/each}
	</select>
	<button class="btn" disabled={busy}>Add tag</button>
</form>

<ul>
	{#each ordered as { tag: t, depth } (t.id)}
		<li style="margin-left:{depth}rem" data-testid="tag-row">
			{#if editing === t.id}
				<form class="card edit" onsubmit={(e) => save(e, t)}>
					<label>Name <input bind:value={form.name} required maxlength="100" /></label>
					<label>
						Inside
						<select bind:value={form.parent}>
							<option value="">Top level</option>
							{#each ordered as { tag } (tag.id)}
								{#if tag.id !== t.id}<option value={tag.id}>{label(tags, tag.id)}</option>{/if}
							{/each}
						</select>
					</label>
					<label>
						Other names it can be found by, separated by commas
						<input bind:value={form.aliases} />
					</label>
					<div class="actions">
						<button class="btn" disabled={busy}>Save</button>
						<button type="button" class="btn secondary" onclick={() => (editing = null)}>Cancel</button>
						<button type="button" class="btn secondary danger" disabled={busy} onclick={() => remove(t)}>Delete</button>
					</div>
					<label>
						Or merge it into another tag
						<select bind:value={form.into}>
							<option value="">Choose a tag…</option>
							{#each ordered as { tag } (tag.id)}
								{#if tag.id !== t.id}<option value={tag.id}>{label(tags, tag.id)}</option>{/if}
							{/each}
						</select>
					</label>
					<div><button type="button" class="btn secondary" disabled={busy || !form.into} onclick={() => merge(t)}>Merge</button></div>
				</form>
			{:else}
				<div class="row">
					<span>
						{t.name}
						<span class="muted small">· {t.count}{t.aliases.length ? ` · ${t.aliases.join(', ')}` : ''}</span>
					</span>
					<button class="btn secondary" onclick={() => edit(t)}>Edit</button>
				</div>
			{/if}
		</li>
	{/each}
</ul>

<style>
	.new {
		display: flex;
		gap: 0.5rem;
		flex-wrap: wrap;
		margin-bottom: 1rem;
	}
	input,
	select {
		min-height: 44px;
		padding: 0.5rem 0.75rem;
		border: 1px solid var(--border);
		border-radius: var(--radius);
		background: var(--bg);
		color: var(--ink);
		font: inherit;
		min-width: 0;
		max-width: 100%;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: 0.35rem;
	}
	.row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 0.75rem;
		overflow-wrap: anywhere;
	}
	.small {
		font-size: 0.8rem;
	}
	.edit {
		display: grid;
		gap: 0.75rem;
		max-width: 28rem;
	}
	.edit label {
		display: grid;
		gap: 0.3rem;
		min-width: 0;
	}
	.actions {
		display: flex;
		gap: 0.5rem;
		flex-wrap: wrap;
	}
	.danger {
		color: var(--danger);
	}
</style>
