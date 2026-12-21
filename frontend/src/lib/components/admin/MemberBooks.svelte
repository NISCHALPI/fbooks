<script lang="ts">
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import { problem } from '#lib/catalog.js';
	import { dialogs, toasts } from '#lib/ui/overlays.svelte.js';
	import { onMount } from 'svelte';

	type Member = components['schemas']['Member'];

	/** The titles of someone's personal books (Q5). Nothing else about them can be seen. */
	let { member, onremoved }: { member: Member; onremoved: () => void } = $props();

	let titles = $state.raw<components['schemas']['PersonalTitle'][] | null>(null);
	let error = $state('');

	async function load() {
		const res = await server
			.GET('/api/admin/members/{id}/books', { params: { path: { id: member.id } } })
			.catch(() => null);
		if (res?.data) titles = res.data;
		else error = 'Couldn’t load the titles.';
	}
	onMount(() => void load());

	async function remove(book_id: string, title: string) {
		const reason = await dialogs.prompt({
			title: `Remove “${title}” from ${member.name}?`,
			body: 'The file is deleted for good. This can’t be undone.',
			label: `Reason (${member.name} will see this)`,
			confirm: 'Remove book',
			danger: true
		});
		if (!reason) return;
		const res = await server
			.DELETE('/api/admin/members/{id}/books/{book_id}', {
				params: { path: { id: member.id, book_id } },
				body: { reason }
			})
			.catch(() => null);
		if (!res?.response.ok) toasts.error(problem(res?.error));
		await load();
		onremoved();
	}
</script>

<div class="titles" data-testid="titles">
	{#if error}<p class="alert" role="alert">{error}</p>{/if}
	{#if titles && !titles.length}<p class="muted small">No personal books.</p>{/if}
	<ul>
		{#each titles ?? [] as t (t.id)}
			<li>
				<span>{t.title}</span>
				<button class="btn ghost" onclick={() => remove(t.id, t.title)}>Remove</button>
			</li>
		{/each}
	</ul>
</div>

<style>
	.titles {
		flex-basis: 100%;
		border-top: 1px solid var(--border);
		padding-top: var(--space-8);
	}
	p {
		margin: 0;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-16);
		overflow-wrap: anywhere;
	}
	.small {
		font-size: var(--text-14);
	}
</style>
