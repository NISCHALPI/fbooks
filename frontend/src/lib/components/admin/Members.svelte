<script lang="ts">
	import { dialogs } from '#lib/ui/overlays.svelte.js';
	import { server } from '#lib/api/client.js';
	import MemberBooks from '#lib/components/admin/MemberBooks.svelte';
	import type { components } from '#lib/api/server-schema.js';
	import { formatBytes } from '#lib/errors.js';
	import { fullDate } from '#lib/time.js';
	import { onMount } from 'svelte';

	type Member = components['schemas']['Member'];
	type Storage = components['schemas']['ServerStorage'];

	const GB = 1024 ** 3;

	let members = $state.raw<Member[]>([]);
	let storage = $state.raw<Storage | null>(null);
	let error = $state('');
	// Whose titles are open.
	let showing = $state<string | null>(null);

	async function load() {
		const [list, disk] = await Promise.all([
			server.GET('/api/admin/members').catch(() => null),
			server.GET('/api/admin/storage').catch(() => null)
		]);
		if (list?.data) members = list.data;
		if (disk?.data) storage = disk.data;
		if (!list?.data || !disk?.data) error = 'Couldn’t load members.';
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

	async function remove(m: Member) {
		const reason = await dialogs.prompt({
			title: `Remove ${m.name}?`,
			body: 'For 7 days they can only download their books, then their account is deleted. They see your reason, and only an owner can invite them back. Once they have their books, stop sharing the server with them in Tailscale.',
			label: 'Reason',
			maxlength: 2000,
			confirm: 'Remove',
			danger: true
		});
		if (reason === null) return;
		await change(() =>
			server.POST('/api/admin/members/{id}/remove', {
				params: { path: { id: m.id } },
				body: { reason }
			})
		);
	}

	const undoRemoval = (m: Member) =>
		change(() =>
			server.POST('/api/admin/members/{id}/undo-removal', { params: { path: { id: m.id } } })
		);

	async function deleteNow(m: Member) {
		const ok = await dialogs.ask({
			title: `Delete ${m.name}’s account now?`,
			body: 'Their personal books, notes and reading history are deleted at once, with no time to download. Accepted catalog books stay. Only an owner can invite them back. Backups keep copies of files.',
			confirm: 'Delete now',
			danger: true
		});
		if (!ok) return;
		await change(() =>
			server.DELETE('/api/admin/members/{id}', { params: { path: { id: m.id } } })
		);
	}

	/** Asks for a size in GB; `null` if cancelled or not a size. */
	async function askGigabytes(title: string, now: number): Promise<number | null> {
		const text = await dialogs.prompt({
			title,
			body: 'Lowering a limit stops new uploads. Nothing is deleted.',
			label: 'Limit in GB',
			value: String(Math.round((now / GB) * 100) / 100),
			confirm: 'Save'
		});
		if (text === null) return null;
		const gigabytes = Number(text.replace(',', '.'));
		if (!Number.isFinite(gigabytes) || gigabytes < 0 || gigabytes > 1_000_000) {
			error = 'Type a number of GB, such as 2 or 0.5.';
			return null;
		}
		return Math.round(gigabytes * GB);
	}

	async function setLimit(m: Member) {
		error = '';
		const bytes = await askGigabytes(`Upload limit for ${m.name}`, m.limit_bytes);
		if (bytes === null) return;
		await change(() =>
			server.PUT('/api/admin/members/{id}/upload-limit', {
				params: { path: { id: m.id } },
				body: { limit_bytes: bytes }
			})
		);
	}

	const useDefault = (m: Member) =>
		change(() =>
			server.PUT('/api/admin/members/{id}/upload-limit', {
				params: { path: { id: m.id } },
				body: { limit_bytes: null }
			})
		);

	async function setDefault() {
		error = '';
		const bytes = await askGigabytes('Default upload limit', storage!.default_limit_bytes);
		if (bytes === null) return;
		await change(() =>
			server.PUT('/api/admin/storage', { body: { default_limit_bytes: bytes } })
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

{#if storage}
	<div class="card storage" data-testid="server-storage">
		<div>
			<div>Disk: {formatBytes(storage.disk_free_bytes)} free of {formatBytes(storage.disk_total_bytes)}. Books take {formatBytes(storage.books_bytes)}.</div>
			<div class="muted small">Each person may upload {formatBytes(storage.default_limit_bytes)} unless given their own limit.</div>
			{#if storage.disk_free_bytes < storage.min_free_bytes}
				<p class="alert mt-2" role="alert">
					The disk is nearly full, so uploads are paused until {formatBytes(storage.min_free_bytes)} is free.
				</p>
			{/if}
		</div>
		{#if storage.can_change_default}
			<button class="btn secondary" onclick={setDefault}>Change default</button>
		{/if}
	</div>
{/if}

<ul>
	{#each members as m (m.id)}
		<li class="card" data-testid="member">
			<div>
				<strong>{m.name}</strong>
				{#if m.role !== 'member'}<span class="muted small">· {m.role}</span>{/if}
				{#if m.suspended}<span class="suspended small">· suspended</span>{/if}
				{#if m.leaving}<span class="suspended small">· removed</span>{/if}
				<div class="muted small">
					{m.email ?? 'no email'}{m.invited_by ? ` · invited by ${m.invited_by}` : ''}
				</div>
				<div class="muted small" data-testid="usage">
					{formatBytes(m.used_bytes)} of {formatBytes(m.limit_bytes)} used{m.upload_limit_bytes == null ? '' : ' (own limit)'}
				</div>
				{#if m.leaving}
					<div class="small" data-testid="leaving">
						Removed{m.leaving.removed_by ? ` by ${m.leaving.removed_by}` : ''}: {m.leaving.reason}.
						Can download until {fullDate(m.leaving.purge_after)}.
					</div>
				{/if}
			</div>
			<div class="actions">
				{#if m.can_set_limit && !m.leaving}
					<button class="btn secondary" onclick={() => setLimit(m)}>Set limit</button>
					{#if m.upload_limit_bytes != null}
						<button class="btn secondary" onclick={() => useDefault(m)}>Use default</button>
					{/if}
				{/if}
				{#if m.can_see_titles}
					<button
						class="btn secondary"
						aria-expanded={showing === m.id}
						onclick={() => (showing = showing === m.id ? null : m.id)}
					>
						Titles
					</button>
				{/if}
				{#if m.can_change_role && !m.leaving}
					<button class="btn secondary" onclick={() => setRole(m, m.role === 'admin' ? 'member' : 'admin')}>
						{m.role === 'admin' ? 'Remove as admin' : 'Make admin'}
					</button>
				{/if}
				{#if m.can_suspend && !m.leaving}
					<button class="btn secondary" onclick={() => setSuspended(m, !m.suspended)}>
						{m.suspended ? 'Unsuspend' : 'Suspend'}
					</button>
				{/if}
				{#if m.can_remove}
					<button class="btn secondary" onclick={() => remove(m)}>Remove</button>
				{/if}
				{#if m.can_undo_removal}
					<button class="btn secondary" onclick={() => undoRemoval(m)}>Undo removal</button>
				{/if}
				{#if m.can_delete_now}
					<button class="btn secondary" onclick={() => deleteNow(m)}>Delete now</button>
				{/if}
			</div>
			{#if showing === m.id}
				<MemberBooks member={m} onremoved={load} />
			{/if}
		</li>
	{/each}
</ul>

<style>
	.storage {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-16);
		padding: var(--space-12) var(--space-16);
		margin-bottom: var(--space-16);
	}
	ul {
		list-style: none;
		padding: 0;
		margin: 0;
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
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-8);
	}
	.small {
		font-size: var(--text-14);
	}
	.suspended {
		color: var(--danger);
	}
</style>
