<script lang="ts">
	import { DOWNLOAD_URL } from '#lib/account.js';
	import Logo from '#lib/components/Logo.svelte';
	import { session } from '#lib/session.svelte.js';
	import { fullDate } from '#lib/time.js';
	import { goto } from '$app/navigation';

	const leaving = $derived(session.user?.leaving);

	async function signOut() {
		await session.logout();
		await goto('/login');
	}
</script>

<svelte:head><title>Your account · fbooks</title></svelte:head>

{#if leaving}
	<div class="text-center text-2xl"><Logo /></div>
	<h1>Your account is being removed</h1>
	<p>Reason given: <strong class="reason">{leaving.reason}</strong></p>
	<p>
		Until {fullDate(leaving.purge_after)} you can download your personal books, with your notes and
		bookmarks. After that the account and everything in it is deleted.
	</p>
	<div class="actions">
		<a class="btn" href={DOWNLOAD_URL} download>Download my books</a>
		<button class="btn secondary" onclick={signOut}>Sign out</button>
	</div>
{/if}

<style>
	h1 {
		font-size: var(--text-24);
		margin: var(--space-24) 0 var(--space-12);
	}
	.reason {
		overflow-wrap: anywhere;
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-12);
		margin-top: var(--space-20);
	}
</style>
