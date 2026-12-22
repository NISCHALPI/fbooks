<script lang="ts">
	import { DOWNLOAD_URL, deleteAccount, downloadBooks } from '#lib/account.js';
	import { session } from '#lib/session.svelte.js';
</script>

<svelte:head><title>Your account · fbooks</title></svelte:head>

<div class="page-head"><h1>Your account</h1></div>

<section class="card">
	<h2>Take your books with you</h2>
	<p class="muted">One zip file of your personal books, with your notes, highlights and bookmarks.</p>
	<a class="btn secondary" href={DOWNLOAD_URL} onclick={downloadBooks} download>Download my books</a>
</section>

<section class="card">
	<h2>Terms and privacy</h2>
	<p class="muted">What fbooks keeps, who can see what, and what you agreed to.</p>
	<a class="btn secondary" href="/terms">Read the terms</a>
</section>

<section class="card danger-zone">
	<h2>Delete your account</h2>
	{#if session.user?.role === 'owner'}
		<p class="muted">
			You own this server, so your account can’t be deleted here. Take your address off the owner
			list first.
		</p>
	{:else}
		<p class="muted">Deleted at once, with your personal books, notes and reading history.</p>
		<button class="btn danger" onclick={deleteAccount}>Delete my account</button>
	{/if}
</section>

<style>
	section {
		padding: var(--space-16) var(--space-20);
		margin-bottom: var(--space-16);
		max-width: 36rem;
	}
	h2 {
		font-size: var(--text-16);
		margin: 0 0 var(--space-4);
	}
	p {
		margin: 0 0 var(--space-14);
	}
</style>
