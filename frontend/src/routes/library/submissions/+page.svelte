<script lang="ts">
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Send from '@lucide/svelte/icons/send';
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import { askForRemoval, problem } from '#lib/catalog.js';
	import { dialogs, toasts } from '#lib/ui/overlays.svelte.js';
	import { fullDate } from '#lib/time.js';
	import { onMount } from 'svelte';

	type Submission = components['schemas']['MySubmission'];

	let items = $state.raw<Submission[] | null>(null);
	let error = $state('');

	async function load() {
		const res = await server.GET('/api/submissions').catch(() => null);
		if (res?.data) items = res.data;
		else error = 'Couldn’t load your submissions.';
	}
	onMount(load);

	async function withdraw(s: Submission) {
		const ok = await dialogs.ask({
			title: `Withdraw “${s.title}”?`,
			body: 'It leaves the review queue. Your own book isn’t touched.',
			confirm: 'Withdraw'
		});
		if (!ok) return;
		const res = await server
			.POST('/api/submissions/{id}/withdraw', { params: { path: { id: s.id } } })
			.catch(() => null);
		if (!res?.response.ok) toasts.error(problem(res?.error));
		await load();
	}

	async function ask(s: Submission) {
		const sent = await askForRemoval(s.id, s.title);
		if (sent === false) toasts.error('That didn’t work. Try again.');
		await load();
	}
</script>

<svelte:head><title>Your submissions · fbooks</title></svelte:head>

<div class="page-head"><h1>Your submissions</h1></div>
<p class="muted text-sm">
	The copies you sent to the catalog. <a href="/library">Back to your library</a>
</p>

{#if error}<p class="alert" role="alert">{error}</p>{/if}

{#if items && !items.length}
	<EmptyState icon={Send} title="Nothing submitted" compact>
		Submit a book to the catalog from its Details page.
	</EmptyState>
{/if}

<ul>
	{#each items ?? [] as s (s.id)}
		<li class="card" data-testid="submission">
			<div class="min-w-0">
				{#if s.status === 'published'}
					<a href="/book/{s.id}"><strong>{s.title}</strong></a>
				{:else}
					<strong>{s.title}</strong>
				{/if}
				<div class="muted text-sm">
					{s.status === 'pending' ? 'Waiting for review' : 'In the catalog'} · sent {fullDate(s.submitted_at)}
					{#if s.removal_requested}· removal requested{/if}
				</div>
			</div>
			{#if s.status === 'pending'}
				<button class="btn secondary" onclick={() => withdraw(s)}>Withdraw</button>
			{:else if !s.removal_requested}
				<button class="btn secondary" onclick={() => ask(s)}>Ask for removal</button>
			{/if}
		</li>
	{/each}
</ul>

<style>
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-8);
	}
	li {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-16);
		padding: var(--space-12) var(--space-16);
		overflow-wrap: anywhere;
	}
</style>
