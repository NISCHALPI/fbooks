<script lang="ts">
	import { dialogs } from '#lib/ui/overlays.svelte.js';
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import { onMount } from 'svelte';

	type Invite = components['schemas']['Invite'];

	let invites = $state.raw<Invite[]>([]);
	let error = $state('');
	let email = $state('');
	let uses = $state(1);
	let expires = $state(7);
	let link = $state('');
	let copied = $state(false);
	let busy = $state(false);

	async function load() {
		const res = await server.GET('/api/admin/invites').catch(() => null);
		if (res?.data) invites = res.data;
		else error = 'Couldn’t load invites.';
	}
	onMount(load);

	async function create(e: SubmitEvent) {
		e.preventDefault();
		if (busy) return; // Enter in a field still submits while the button shows its spinner
		busy = true;
		error = '';
		link = '';
		copied = false;
		const res = await server
			.POST('/api/admin/invites', {
				body: { locked_email: email.trim() || null, max_uses: uses, expires_in_days: expires }
			})
			.catch(() => null);
		if (res?.data) {
			link = res.data.url;
			email = '';
			await load();
		} else error = 'Couldn’t create the invite. Check the values and try again.';
		busy = false;
	}

	async function copy() {
		try {
			await navigator.clipboard.writeText(link);
			copied = true;
		} catch {
			error = 'Couldn’t copy automatically. Select the link and copy it.';
		}
	}

	async function revoke(i: Invite) {
		const ok = await dialogs.ask({
			title: 'Revoke this invite?',
			body: 'Anyone who has the link won’t be able to use it.',
			confirm: 'Revoke invite',
			danger: true
		});
		if (!ok) return;
		error = '';
		const res = await server
			.POST('/api/admin/invites/{id}/revoke', { params: { path: { id: i.id } } })
			.catch(() => null);
		if (!res?.response.ok) error = 'Couldn’t revoke that invite.';
		await load();
	}

	const date = (iso: string) => new Date(iso).toLocaleDateString();
</script>

{#if error}<p class="alert" role="alert">{error}</p>{/if}

<form class="card form" onsubmit={create}>
	<h2>New invite</h2>
	<label>
		Only for this email (optional)
		<input type="email" bind:value={email} placeholder="Anyone with the link" maxlength="320" aria-describedby="invite-email-help" />
		<span class="help" id="invite-email-help">Leave empty and anyone with the link can join.</span>
	</label>
	<label>
		How many people can use it
		<input type="number" bind:value={uses} min="1" max="100" required aria-describedby="invite-uses-help" />
		<span class="help" id="invite-uses-help">From 1 to 100.</span>
	</label>
	<label>
		Expires after (days)
		<input type="number" bind:value={expires} min="1" max="90" required aria-describedby="invite-expires-help" />
		<span class="help" id="invite-expires-help">At most 90 days.</span>
	</label>
	<div><button class="btn" aria-busy={busy}>Create invite link</button></div>
</form>

{#if link}
	<div class="card created" role="status">
		<p><strong>Copy this link now.</strong> It won’t be shown again.</p>
		<code data-testid="invite-link">{link}</code>
		<div><button class="btn secondary" onclick={copy}>{copied ? 'Copied' : 'Copy link'}</button></div>
	</div>
{/if}

{#if invites.length}
	<ul class="rows">
		{#each invites as i (i.id)}
			<li class="card" data-testid="invite">
				<div>
					<strong>{i.locked_email ?? 'Anyone with the link'}</strong>
					<span class="state" data-state={i.state}>{i.state}</span>
					<div class="muted small">
						Used {i.uses} of {i.max_uses} · expires {date(i.expires_at)}
						· made by {i.created_by}
						{#if i.joined.length}· joined: {i.joined.join(', ')}{/if}
					</div>
				</div>
				{#if i.state === 'active'}
					<button class="btn secondary" onclick={() => revoke(i)}>Revoke</button>
				{/if}
			</li>
		{/each}
	</ul>
{/if}

<style>
	.form,
	.created {
		display: grid;
		gap: 0.75rem;
		max-width: 28rem;
		margin-bottom: 1rem;
	}
	.form h2,
	.created p {
		margin: 0;
		font-size: 1.1rem;
	}
	code {
		overflow-wrap: anywhere;
		user-select: all;
	}
	.rows {
		list-style: none;
		padding: 0;
		margin: 0;
		display: grid;
		gap: 0.5rem;
	}
	.rows li {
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
	.state {
		font-size: 0.75rem;
		margin-left: 0.4rem;
		padding: 0.1rem 0.45rem;
		border-radius: 999px;
		border: 1px solid var(--border);
		color: var(--muted);
	}
	.state[data-state='active'] {
		color: var(--ok);
		border-color: currentColor;
	}
</style>
