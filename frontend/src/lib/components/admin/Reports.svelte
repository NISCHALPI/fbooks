<script lang="ts">
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import ShieldCheck from '@lucide/svelte/icons/shield-check';
	import { dialogs } from '#lib/ui/overlays.svelte.js';
	import { api } from '#lib/api/client.js';
	import type { components } from '#lib/api/schema.js';
	import { onMount } from 'svelte';

	type Report = components['schemas']['ReportOut'];

	let reports = $state.raw<Report[]>([]);
	let error = $state('');
	let loaded = $state(false);

	async function load() {
		const res = await api.GET('/api/admin/reports').catch(() => null);
		if (res?.data) {
			reports = res.data;
			loaded = true;
		} else error = 'Couldn’t load reports.';
	}
	onMount(() => void load());

	async function act(call: () => Promise<{ response: Response }>) {
		error = '';
		const res = await call().catch(() => null);
		if (!res?.response.ok) error = 'That didn’t work. Try again.';
		await load();
	}

	function dismiss(r: Report) {
		const params = { path: { report_id: r.id } };
		return act(() => api.POST('/api/admin/reports/{report_id}/dismiss', { params }));
	}

	async function takeDown(r: Report) {
		const reason = await dialogs.prompt({
			title: `Take down “${r.title}”?`,
			body: 'It leaves the catalog and every member’s library, and can’t be submitted again.',
			label: 'Reason (the owner will see this)',
			confirm: 'Take down',
			danger: true
		});
		if (!reason) return;
		const params = { path: { book_id: r.book_id } };
		return act(() => api.POST('/api/admin/books/{book_id}/takedown', { params, body: { reason } }));
	}
</script>

{#if error}<p class="alert" role="alert">{error}</p>{/if}

{#if loaded && !reports.length}
	<EmptyState icon={ShieldCheck} title="All clear" compact>No open reports.</EmptyState>
{/if}
<ul>
	{#each reports as r (r.id)}
		<li class="card" data-testid="report">
			<div>
				{#if r.visibility === 'public'}
					<a href="/book/{r.book_id}"><strong>{r.title}</strong></a>
				{:else}
					<strong>{r.title}</strong> <span class="muted small">(no longer in the catalog)</span>
				{/if}
				<div class="muted small">
					Reported by {r.reporter_name ?? 'a former member'} · {new Date(r.created_at).toLocaleDateString()}
				</div>
			</div>
			<p>{r.reason}</p>
			<div class="actions">
				<button class="btn secondary" onclick={() => dismiss(r)}>Dismiss</button>
				<button class="btn secondary danger" onclick={() => takeDown(r)}>Take down</button>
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
		gap: 0.6rem;
		overflow-wrap: anywhere;
	}
	li p {
		margin: 0;
		white-space: pre-wrap;
	}
	.small {
		font-size: 0.85rem;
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
