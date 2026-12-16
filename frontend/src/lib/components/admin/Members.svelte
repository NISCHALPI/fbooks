<script lang="ts">
	import { dialogs } from '#lib/ui/overlays.svelte.js';
	import { api } from '#lib/api/client.js';
	import type { components } from '#lib/api/schema.js';
	import { session } from '#lib/session.svelte.js';
	import { onMount } from 'svelte';

	type Member = components['schemas']['MemberOut'];

	let members = $state.raw<Member[]>([]);
	let error = $state('');

	async function load() {
		const res = await api.GET('/api/admin/users').catch(() => null);
		if (res?.data) members = res.data;
		else error = 'Couldn’t load members.';
	}
	onMount(load);

	async function setSuspended(m: Member, suspend: boolean) {
		if (
			suspend &&
			!(await dialogs.ask({
				title: `Suspend ${m.name}?`,
				body: 'They’re signed out at once and can’t sign in until you unsuspend them. Their books stay.',
				confirm: 'Suspend',
				danger: true
			}))
		)
			return;
		error = '';
		const params = { path: { user_id: m.id } };
		const res = await (
			suspend
				? api.POST('/api/admin/users/{user_id}/suspend', { params })
				: api.POST('/api/admin/users/{user_id}/unsuspend', { params })
		).catch(() => null);
		if (!res?.response.ok) error = 'That didn’t work. Try again.';
		await load();
	}
</script>

{#if error}<p class="alert" role="alert">{error}</p>{/if}

<ul>
	{#each members as m (m.id)}
		<li class="card" data-testid="member">
			<div>
				<strong>{m.name}</strong>
				{#if m.role === 'admin'}<span class="muted small">· admin</span>{/if}
				{#if m.status === 'suspended'}<span class="suspended small">· suspended</span>{/if}
				<div class="muted small">{m.email ?? 'no email'}</div>
			</div>
			{#if m.id !== session.user?.id}
				<button class="btn secondary" onclick={() => setSuspended(m, m.status === 'active')}>
					{m.status === 'active' ? 'Suspend' : 'Unsuspend'}
				</button>
			{/if}
		</li>
	{/each}
</ul>

<style>
	ul {
		list-style: none;
		padding: 0;
		margin: 0;
		display: grid;
		gap: 0.5rem;
	}
	li {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 1rem;
		padding: 0.75rem 1rem;
		overflow-wrap: anywhere;
	}
	.small {
		font-size: 0.85rem;
	}
	.suspended {
		color: var(--danger);
	}
</style>
