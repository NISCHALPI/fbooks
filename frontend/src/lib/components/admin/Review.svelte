<script lang="ts">
	import { typeLabel } from '#lib/documentTypes.js';
	import BookCover from '#lib/components/BookCover.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Inbox from '@lucide/svelte/icons/inbox';
	import { dialogs } from '#lib/ui/overlays.svelte.js';
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import TagPicker from '#lib/components/TagPicker.svelte';
	import { problem } from '#lib/catalog.js';
	import { label, loadTags, type Tag } from '#lib/tags.js';
	import { onMount } from 'svelte';

	/** A waiting book, with what the admin has settled on so far. */
	type Item = components['schemas']['Review'] & { picked: string[]; newName: string };

	let items = $state<Item[]>([]);
	let tags = $state.raw<Tag[]>([]);
	let error = $state('');
	let loaded = $state(false);
	let busy = $state(false);

	async function load() {
		try {
			const [t, res] = await Promise.all([loadTags('catalog'), server.GET('/api/admin/submissions')]);
			if (!res.data) throw new Error();
			tags = t;
			items = res.data.map((i) => ({
				...i,
				picked: i.tag_ids,
				newName: i.suggested_tag?.name ?? ''
			}));
			loaded = true;
		} catch {
			error = 'Couldn’t load the review queue.';
		}
	}
	onMount(() => void load());

	async function decide(call: () => Promise<{ response: Response; error?: unknown }>) {
		busy = true;
		error = '';
		const res = await call().catch(() => null);
		if (!res?.response.ok) error = problem(res?.error);
		await load();
		busy = false;
	}

	function approve(i: Item) {
		const params = { path: { id: i.book.id } };
		const new_tag = i.newName.trim()
			? { name: i.newName, parent_id: i.suggested_tag?.parent_id ?? null }
			: null;
		return decide(() =>
			server.POST('/api/admin/submissions/{id}/approve', {
				params,
				body: { tag_ids: i.picked, new_tag }
			})
		);
	}

	async function reject(i: Item) {
		const reason = await dialogs.prompt({
			title: `Reject “${i.book.title}”?`,
			body: 'They can fix it and submit it again.',
			label: 'Reason (they will see this)',
			confirm: 'Reject'
		});
		if (!reason) return;
		const params = { path: { id: i.book.id } };
		return decide(() => server.POST('/api/admin/submissions/{id}/reject', { params, body: { reason } }));
	}
</script>

{#if error}<p class="alert" role="alert">{error}</p>{/if}

{#if loaded && !items.length}
	<EmptyState icon={Inbox} title="All caught up" compact>Nothing is waiting for review.</EmptyState>
{/if}
<ul>
	{#each items as i (i.book.id)}
		{@const b = i.book}
		<li class="card" data-testid="review">
			<div class="cover" aria-hidden="true">
				<BookCover id={b.id} title={b.title} author={b.author} hasCover={b.has_cover} format={b.format} type={b.document_type} />
			</div>
			<div class="body">
				<div>
					<strong class="title">{b.title}</strong>
					<div class="muted small">
						{[b.author, b.publisher, b.published_year, b.edition, b.isbn].filter(Boolean).join(', ')}
					</div>
					<div class="muted small">
						{typeLabel(b.document_type) ?? 'No type'}, {b.format.toUpperCase()}, from {i.submitted_by ?? 'a former member'}
					</div>
				</div>
				{#if b.description}<p class="desc">{b.description}</p>{/if}
				<TagPicker {tags} value={i.picked} disabled={busy} onchange={(ids) => (i.picked = ids)} />
				{#if i.suggested_tag}
					<label class="small">
						Suggested new tag{i.suggested_tag.parent_id && tags.length
							? ` under ${label(tags, i.suggested_tag.parent_id)}`
							: ''} (change it, or clear it to leave it out)
						<input bind:value={i.newName} maxlength="100" />
					</label>
				{/if}
				<div class="actions">
					<a class="btn secondary" href="/read/{b.id}">Read it</a>
					<a class="btn secondary" href="/book/{b.id}">Edit details</a>
					<button class="btn" disabled={busy || (!i.picked.length && !i.newName.trim())} onclick={() => approve(i)}>
						Approve
					</button>
					<button class="btn secondary" disabled={busy} onclick={() => reject(i)}>Reject</button>
				</div>
			</div>
		</li>
	{/each}
</ul>

<style>
	ul {
		list-style: none;
		padding: 0;
		margin: 0;
		display: grid;
		gap: var(--space-12);
	}
	li {
		display: grid;
		grid-template-columns: 4.5rem minmax(0, 1fr);
		align-items: start;
		gap: var(--space-16) var(--space-20);
		padding: var(--space-16);
		overflow-wrap: anywhere;
	}
	.body {
		display: grid;
		gap: var(--space-12);
		min-width: 0;
	}
	.title {
		font-family: var(--serif);
		font-size: var(--text-16);
	}
	@media (max-width: 479px) {
		li {
			grid-template-columns: minmax(0, 1fr);
		}
		.cover {
			width: 4.5rem;
		}
	}
	.small {
		font-size: var(--text-14);
	}
	label {
		display: grid;
		gap: var(--space-6);
		max-width: 24rem;
	}
	.desc {
		margin: 0;
		white-space: pre-wrap;
	}
	.actions {
		display: flex;
		gap: var(--space-8);
		flex-wrap: wrap;
	}
</style>
