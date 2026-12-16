<script lang="ts">
	import { api } from '#lib/api/client.js';
	import { errorCode, loginMessage } from '#lib/errors.js';
	import { session } from '#lib/session.svelte.js';
	import { goto } from '$app/navigation';
	import { onMount } from 'svelte';

	let { invite = null }: { invite?: string | null } = $props();

	let providers = $state<string[]>([]);
	let devLogin = $state(false);
	let ready = $state(false);
	let sub = $state('');
	let email = $state('');
	let error = $state('');
	let busy = $state(false);

	const query = (p: string) => `/api/auth/${p}/login${invite ? `?invite=${encodeURIComponent(invite)}` : ''}`;
	const label: Record<string, string> = { google: 'Continue with Google', github: 'Continue with GitHub' };

	onMount(async () => {
		const { data } = await api.GET('/api/auth/providers');
		providers = data?.providers ?? [];
		devLogin = data?.dev_login ?? false;
		ready = true;
	});

	async function submitDev(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		error = '';
		const { error: err, response } = await api.POST('/api/auth/dev-login', {
			body: { provider: 'dev', sub, email: email || null, name: sub, email_verified: true, invite: invite ?? null }
		});
		busy = false;
		if (err || !response.ok) {
			error = loginMessage(errorCode(err));
			return;
		}
		await session.load();
		await goto('/library');
	}
</script>

{#if ready}
	<div class="stack">
		{#each providers as p (p)}
			<!-- data-sveltekit-reload: this is a server redirect, not an in-app route -->
			<a class="btn provider" href={query(p)} data-sveltekit-reload>{label[p] ?? p}</a>
		{/each}

		{#if providers.length === 0 && !devLogin}
			<p class="alert">No sign-in provider is configured on this server.</p>
		{/if}

		{#if devLogin}
			<form class="card dev" onsubmit={submitDev}>
				<strong>Development sign-in</strong>
				<span class="muted">Only available when the server runs with dev login enabled.</span>
				<label>
					Identity
					<input type="text" bind:value={sub} required autocomplete="off" />
				</label>
				<label>
					Verified email (optional)
					<input type="email" bind:value={email} autocomplete="off" />
				</label>
				<button class="btn secondary" disabled={busy || !sub}>Sign in</button>
				{#if error}<p class="alert" role="alert">{error}</p>{/if}
			</form>
		{/if}
	</div>
{/if}

<style>
	.stack {
		display: grid;
		gap: 0.75rem;
	}
	.provider {
		min-height: 46px;
	}
	.dev {
		display: grid;
		gap: 0.85rem;
		margin-top: 0.5rem;
		border-style: dashed;
	}
	.dev .muted {
		margin-top: -0.6rem;
		font-size: 0.85rem;
	}
</style>
