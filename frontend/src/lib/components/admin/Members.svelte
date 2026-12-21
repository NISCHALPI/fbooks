<script lang="ts">
	import { dialogs } from '#lib/ui/overlays.svelte.js';
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import { onMount } from 'svelte';

	type Member = components['schemas']['Member'];

	let members = $state.raw<Member[]>([]);
	let error = $state('');

	async function load() {
		const res = await server.GET('/api/admin/members').catch(() => null);
		if (res?.data) members = res.data;
		else error = 'Couldn’t load members.';
	}
	onMount(load);

	/** Runs a change, then shows the list as it now is. */
	async function change(request: () => Promise<{ response: Response }>) {
		error = '';
		const res = await request().catch(() => null);
		if (!res?.response.ok) error = 'That didn’t work. Try again.';
		await load();
	}

	async function setSuspended(m: Member, suspend: boolean) {
		if (
			suspend &&
			!(await dialogs.ask({
				title: `Suspend ${m.name}?`,
				body: 'They’re signed out at once and can’t sign in until you unsuspend them. Their books stay, and invite links they made stop working.',
				confirm: 'Suspend',
				danger: true
			}))
		)
			return;
		const params = { path: { id: m.id } };
		await change(() =>
			suspend
				? server.POST('/api/admin/members/{id}/suspend', { params })
				: server.POST('/api/admin/members/{id}/unsuspend', { params })
		);
	}

	async function setRole(m: Member, role: 'admin' | 'member') {
		const ok = await dialogs.ask(
			role === 'admin'
				? {
						title: `Make ${m.name} an admin?`,
						body: 'Admins invite and suspend members and look after the catalog.',
						confirm: 'Make admin'
					}
				: {
						title: `Remove ${m.name} as admin?`,
						body: 'They stay a member. Invite links they made stop working.',
						confirm: 'Remove as admin',
						danger: true
					}
		);
		if (!ok) return;
		await change(() =>
			server.PUT('/api/admin/members/{id}/role', { params: { path: { id: m.id } }, body: { role } })
		);
	}
</script>

{#if error}<p class="alert" role="alert">{error}</p>{/if}

<ul>
	{#each members as m (m.id)}
		<li class="card" data-testid="member">
			<div>
				<strong>{m.name}</strong>
				{#if m.role !== 'member'}<span class="muted small">· {m.role}</span>{/if}
				{#if m.suspended}<span class="suspended small">· suspended</span>{/if}
				<div class="muted small">
					{m.email ?? 'no email'}{m.invited_by ? ` · invited by ${m.invited_by}` : ''}
				</div>
			</div>
			<div class="actions">
				{#if m.can_change_role}
					<button class="btn secondary" onclick={() => setRole(m, m.role === 'admin' ? 'member' : 'admin')}>
						{m.role === 'admin' ? 'Remove as admin' : 'Make admin'}
					</button>
				{/if}
				{#if m.can_suspend}
					<button class="btn secondary" onclick={() => setSuspended(m, !m.suspended)}>
						{m.suspended ? 'Unsuspend' : 'Suspend'}
					</button>
				{/if}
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
		gap: 0.5rem;
	}
	li {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: 1rem;
		padding: 0.75rem 1rem;
		overflow-wrap: anywhere;
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: 0.5rem;
	}
	.small {
		font-size: 0.85rem;
	}
	.suspended {
		color: var(--danger);
	}
</style>
