<script lang="ts">
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import ShieldCheck from '@lucide/svelte/icons/shield-check';
	import { dialogs } from '#lib/ui/overlays.svelte.js';
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import { problem } from '#lib/catalog.js';
	import { fullDate } from '#lib/time.js';
	import { onMount } from 'svelte';

	type Complaint = components['schemas']['Complaint'];

	let reports = $state.raw<Complaint[]>([]);
	let requests = $state.raw<Complaint[]>([]);
	let error = $state('');
	let loaded = $state(false);

	async function load() {
		const [a, b] = await Promise.all([
			server.GET('/api/admin/reports').catch(() => null),
			server.GET('/api/admin/removal-requests').catch(() => null)
		]);
		if (a?.data && b?.data) {
			reports = a.data;
			requests = b.data;
			loaded = true;
		} else error = 'Couldn’t load reports.';
	}
	onMount(() => void load());

	async function act(call: () => Promise<{ response: Response; error?: unknown }>) {
		error = '';
		const res = await call().catch(() => null);
		if (!res?.response.ok) error = problem(res?.error);
		await load();
	}

	const dismiss = (r: Complaint) =>
		act(() => server.POST('/api/admin/reports/{id}/dismiss', { params: { path: { id: r.id } } }));

	async function takeDown(r: Complaint) {
		const reason = await dialogs.prompt({
			title: `Take down “${r.title}”?`,
			body: 'It leaves the catalog and every member’s library for good, and the file can’t be submitted again.',
			label: 'Reason (members who had it will see this)',
			confirm: 'Take down',
			danger: true
		});
		if (!reason) return;
		const params = { path: { id: r.book_id } };
		await act(() => server.POST('/api/admin/books/{id}/takedown', { params, body: { reason } }));
	}

	async function answer(r: Complaint, approve: boolean) {
		const note = await dialogs.prompt({
			title: `${approve ? 'Remove' : 'Keep'} “${r.title}”?`,
			body: approve
				? 'It leaves the catalog. Members who have it keep it.'
				: 'It stays in the catalog.',
			label: 'Note for them (optional)',
			confirm: approve ? 'Remove it' : 'Refuse',
			optional: true
		});
		if (note === null) return;
		const params = { path: { id: r.id } };
		await act(() =>
			approve
				? server.POST('/api/admin/removal-requests/{id}/approve', { params, body: { note } })
				: server.POST('/api/admin/removal-requests/{id}/refuse', { params, body: { note } })
		);
	}
</script>

{#if error}<p class="alert" role="alert">{error}</p>{/if}

{#if requests.length}
	<h2>Removal requests</h2>
	<ul>
		{#each requests as r (r.id)}
			<li class="card" data-testid="removal-request">
				<div>
					<a href="/book/{r.book_id}"><strong>{r.title}</strong></a>
					<div class="muted small">Asked by {r.by ?? 'a former member'} · {fullDate(r.created_at)}</div>
				</div>
				<p>{r.reason}</p>
				<div class="actions">
					<button class="btn" onclick={() => answer(r, true)}>Remove it</button>
					<button class="btn secondary" onclick={() => answer(r, false)}>Refuse</button>
				</div>
			</li>
		{/each}
	</ul>
	<h2>Reports</h2>
{/if}

{#if loaded && !reports.length}
	<EmptyState icon={ShieldCheck} title="All clear" compact>No open reports.</EmptyState>
{/if}
<ul>
	{#each reports as r (r.id)}
		<li class="card" data-testid="report">
			<div>
				<a href="/book/{r.book_id}"><strong>{r.title}</strong></a>
				<div class="muted small">
					Reported by {r.by ?? 'a former member'} · {fullDate(r.created_at)}
				</div>
			</div>
			<p>{r.reason}</p>
			<div class="actions">
				<button class="btn secondary" onclick={() => dismiss(r)}>Dismiss</button>
				<button class="btn secondary danger-text" onclick={() => takeDown(r)}>Take down</button>
			</div>
		</li>
	{/each}
</ul>

<style>
	h2 {
		font-size: var(--text-18);
	}
	ul {
		list-style: none;
		padding: 0;
		margin: 0 0 var(--space-24);
		display: grid;
		gap: var(--space-12);
	}
	li {
		display: grid;
		gap: var(--space-10);
		padding: var(--space-16);
		overflow-wrap: anywhere;
	}
	li p {
		margin: 0;
		white-space: pre-wrap;
	}
	.small {
		font-size: var(--text-14);
	}
	.actions {
		display: flex;
		gap: var(--space-8);
		flex-wrap: wrap;
	}
	.danger-text {
		color: var(--danger);
	}
</style>
