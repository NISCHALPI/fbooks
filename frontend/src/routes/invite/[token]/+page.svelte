<script lang="ts">
	import { api } from '#lib/api/client.js';
	import SignIn from '#lib/components/SignIn.svelte';
	import { page } from '$app/state';
	import { onMount } from 'svelte';

	const token = $derived(page.params.token ?? '');
	let valid = $state<boolean | null>(null);

	onMount(async () => {
		const { data } = await api.GET('/api/invites/{token}', { params: { path: { token } } });
		valid = data?.valid ?? false;
	});
</script>

<svelte:head><title>You're invited · fbooks</title></svelte:head>

<section class="narrow">
	{#if valid === null}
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
		max-width: 26rem;
		margin: 8vh auto 0;
		display: grid;
		gap: 1rem;
	}
</style>
