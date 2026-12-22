<script lang="ts">
	import Logo from '#lib/components/Logo.svelte';
	import { server } from '#lib/api/client.js';
	import { loginMessage } from '#lib/errors.js';
	import SignIn from '#lib/components/SignIn.svelte';
	import { page } from '$app/state';
	import { onMount } from 'svelte';

	const token = $derived(page.params.token ?? '');
	let valid = $state<boolean | null>(null);
	let problem = $state('');

	async function check() {
		problem = '';
		const res = await server
			.GET('/api/invites/{token}', { params: { path: { token } } })
			.catch(() => null);
		if (res?.data) valid = res.data.valid;
		else if (res?.response.status === 429) problem = loginMessage('rate_limited');
		else problem = 'fbooks couldn’t be reached. Check your connection and try again.';
	}
	onMount(check);
</script>

<svelte:head><title>You're invited · fbooks</title></svelte:head>

<section class="narrow">
	<span class="text-4xl" aria-hidden="true"><Logo /></span>
	{#if problem}
		<h1>Your invitation couldn’t be checked</h1>
		<p class="alert" role="alert">{problem}</p>
		<button class="btn secondary" onclick={check}>Try again</button>
	{:else if valid === null}
		<p class="muted" aria-live="polite">Checking your invitation…</p>
	{:else if valid}
		<h1>You're invited</h1>
		<p class="muted">Sign in to create your account and join the library.</p>
		<SignIn invite={token} />
	{:else}
		<h1>This invite can't be used</h1>
		<p class="alert" role="alert">
			The link is invalid, has already been used, was revoked, or has expired. Ask the person who
			invited you for a new one.
		</p>
		<a class="btn secondary" href="/login">Back to sign in</a>
	{/if}
</section>

<style>
	.narrow {
		display: grid;
		gap: var(--space-12);
	}
	h1 {
		margin: var(--space-24) 0 0;
		font-size: var(--text-24);
	}
	p {
		margin: 0 0 var(--space-12);
	}
</style>
