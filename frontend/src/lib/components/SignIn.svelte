<script lang="ts">
	import { server } from '#lib/api/client.js';
	import { errorCode, loginMessage } from '#lib/errors.js';
	import { session } from '#lib/session.svelte.js';
	import { goto } from '$app/navigation';
	import { onMount } from 'svelte';

	let { invite = null }: { invite?: string | null } = $props();

	let providers = $state<string[]>([]);
	let testSignIn = $state(false);
	let ready = $state(false);
	let failed = $state(false);
	let identity = $state('');
	let email = $state('');
	let error = $state('');
	let busy = $state(false);

	const query = (p: string) => `/api/auth/${p}/login${invite ? `?invite=${encodeURIComponent(invite)}` : ''}`;
	const label: Record<string, string> = { google: 'Continue with Google', github: 'Continue with GitHub' };

	async function load() {
		const res = await server.GET('/api/auth/providers').catch(() => null);
		failed = !res?.data;
		if (!res?.data) return;
		providers = res.data.providers;
		testSignIn = res.data.test_sign_in;
		ready = true;
	}
	onMount(load);

	async function submitTest(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		error = '';
		const { error: err, response } = await server.POST('/api/auth/test-sign-in', {
			body: { identity, email: email || null, invite }
		});
		busy = false;
		if (err || !response.ok) {
			error = loginMessage(errorCode(err));
			return;
		}
		await session.load();
		await goto(session.user?.terms_accepted ? '/library' : '/terms');
	}
</script>

{#if failed}
	<p class="alert" role="alert">fbooks couldn’t be reached. Check your connection.</p>
	<button class="btn secondary" onclick={load}>Try again</button>
{/if}
{#if ready}
	<div class="stack">
		{#each providers as p (p)}
			<!-- data-sveltekit-reload: this is a server redirect, not an in-app route -->
			<a class="btn provider" href={query(p)} data-sveltekit-reload>{label[p] ?? p}</a>
		{/each}

		{#if providers.length === 0 && !testSignIn}
			<p class="alert">No sign-in provider is configured on this server.</p>
		{/if}

		{#if testSignIn}
			<form class="card dev" onsubmit={submitTest}>
				<strong>Test sign-in</strong>
				<span class="muted">Only available when the server runs with test sign-in allowed.</span>
				<label>
					Identity
					<input type="text" bind:value={identity} required autocomplete="off" />
				</label>
				<label>
					Verified email (optional)
					<input type="email" bind:value={email} autocomplete="off" />
				</label>
				<button class="btn secondary" disabled={busy || !identity}>Sign in</button>
				{#if error}<p class="alert" role="alert">{error}</p>{/if}
			</form>
		{/if}
	</div>
{/if}

<style>
	.stack {
		display: grid;
		gap: var(--space-12);
	}
	.provider {
		min-height: 46px;
	}
	.dev {
		display: grid;
		gap: var(--space-14);
		margin-top: var(--space-8);
		border-style: dashed;
	}
	.dev .muted {
		margin-top: calc(-1 * var(--space-10));
		font-size: var(--text-14);
	}
</style>
