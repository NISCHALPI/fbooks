<script lang="ts">
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Inbox from '@lucide/svelte/icons/inbox';
	import { dialogs } from '#lib/ui/overlays.svelte.js';
	import { api } from '#lib/api/client.js';
	import type { components } from '#lib/api/schema.js';
	import TagPicker from '#lib/components/TagPicker.svelte';
	import { loadTags, type Tag } from '#lib/tags.js';
	import { onMount } from 'svelte';

	type Item = components['schemas']['ReviewItem'];

	let items = $state<Item[]>([]);
	let tags = $state.raw<Tag[]>([]);
	let error = $state('');
	let loaded = $state(false);
	let busy = $state(false);

	async function load() {
		try {
			const [t, res] = await Promise.all([loadTags('catalog'), api.GET('/api/admin/review')]);
			if (!res.data) throw new Error();
			tags = t;
			items = res.data;
			loaded = true;
		} catch {
			error = 'Couldn’t load the review queue.';
		}
	}
	onMount(() => void load());

	async function decide(call: () => Promise<{ response: Response }>) {
		busy = true;
		error = '';
		const res = await call().catch(() => null);
		if (res?.response.status === 409)
			error = 'This book is no longer waiting for review. Its owner may have withdrawn it.';
		else if (!res?.response.ok) error = 'That didn’t work. Check the tags and try again.';
		await load();
		busy = false;
	}

	function approve(i: Item) {
		const params = { path: { book_id: i.book.id } };
		const body = { tag_ids: i.catalog_tags };
		return decide(() => api.POST('/api/admin/books/{book_id}/approve', { params, body }));
	}

	async function reject(i: Item) {
		const reason = await dialogs.prompt({
			title: `Reject “${i.book.title}”?`,
			body: 'The owner can fix it and submit it again.',
			label: 'Reason (the owner will see this)',
			confirm: 'Reject'
		});
		if (!reason) return;
		const params = { path: { book_id: i.book.id } };
		return decide(() => api.POST('/api/admin/books/{book_id}/reject', { params, body: { reason } }));
	}
</script>

{#if error}<p class="alert" role="alert">{error}</p>{/if}

{#if loaded && !items.length}
	<EmptyState icon={Inbox} title="All caught up" compact>Nothing is waiting for review.</EmptyState>
{/if}
<ul>
	{#each items as i (i.book.id)}
		<li class="card" data-testid="review">
			<div>
				<strong>{i.book.title}</strong>
				<div class="muted small">
					{i.book.author ?? 'Unknown author'} · {i.book.format.toUpperCase()} · from {i.owner_name}
				</div>
			</div>
			{#if i.book.description}<p class="desc">{i.book.description}</p>{/if}
			{#if i.matches_takedown}
				<p class="alert">This exact file was taken down before.</p>
			{/if}
			<TagPicker {tags} value={i.catalog_tags} disabled={busy} onchange={(ids) => (i.catalog_tags = ids)} />
			<div class="actions">
				<a class="btn secondary" href="/read/{i.book.id}">Read it</a>
				<button class="btn" disabled={busy || !i.catalog_tags.length} onclick={() => approve(i)}>Approve</button>
				<button class="btn secondary" disabled={busy} onclick={() => reject(i)}>Reject</button>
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
		gap: 0.75rem;
	}
	li {
		display: grid;
		gap: 0.75rem;
		overflow-wrap: anywhere;
	}
	.small {
		font-size: 0.85rem;
	}
	.desc,
	li :global(.alert) {
		margin: 0;
	}
	.actions {
		display: flex;
		gap: 0.5rem;
		flex-wrap: wrap;
	}
</style>
