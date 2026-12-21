<script lang="ts">
	import Logo from '#lib/components/Logo.svelte';
	import SignIn from '#lib/components/SignIn.svelte';
	import { loginMessage } from '#lib/errors.js';
	import { page } from '$app/state';

	const message = $derived(loginMessage(page.url.searchParams.get('error')));
</script>

<svelte:head><title>Sign in · fbooks</title></svelte:head>

<section class="narrow">
	<span class="text-4xl" aria-hidden="true"><Logo /></span>
	<h1>Welcome to fbooks</h1>
	<p class="muted">A private library for our group. Membership is by invitation.</p>
	{#if message}<p class="alert" role="alert">{message}</p>{/if}
	<SignIn />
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
