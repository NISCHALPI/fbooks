<script lang="ts">
	import '../app.css';
	import favicon from '#lib/assets/favicon.svg';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { session } from '#lib/session.svelte.js';
	import { onMount } from 'svelte';

	let { children } = $props();

	const isPublic = $derived(
		page.url.pathname.startsWith('/login') || page.url.pathname.startsWith('/invite/')
	);

	onMount(() => session.load());

	$effect(() => {
		if (!session.loaded) return;
		if (!session.user && !isPublic) goto('/login', { replace: true });
		else if (session.user && isPublic) goto('/library', { replace: true });
	});

	async function signOut() {
		await session.logout();
		await goto('/login');
	}
</script>

<svelte:head>
	<link rel="icon" href={favicon} />
	<title>fbooks</title>
</svelte:head>

<a class="skip sr-only" href="#main">Skip to content</a>

<header>
	<div class="container bar">
		<a class="brand" href={session.user ? '/library' : '/login'}>fbooks</a>
		{#if session.user}
			<nav aria-label="Main">
				<a href="/library" aria-current={page.url.pathname.startsWith('/library') ? 'page' : undefined}>Library</a>
				<a href="/catalog" aria-current={page.url.pathname.startsWith('/catalog') ? 'page' : undefined}>Catalog</a>
				<a href="/upload" aria-current={page.url.pathname.startsWith('/upload') ? 'page' : undefined}>Upload</a>
				<a href="/stats" aria-current={page.url.pathname.startsWith('/stats') ? 'page' : undefined}>Stats</a>
				{#if session.user.role === 'admin'}
					<a href="/admin" aria-current={page.url.pathname.startsWith('/admin') ? 'page' : undefined}>Admin</a>
				{/if}
			</nav>
			<div class="who">
				<span class="muted name">{session.user.name}</span>
				<button class="btn secondary small" onclick={signOut}>Sign out</button>
			</div>
		{/if}
	</div>
</header>

<main id="main" class="container">
	{#if !session.loaded || (!session.user && !isPublic)}
		<p class="muted" aria-live="polite">Loading…</p>
	{:else}
		{@render children()}
	{/if}
</main>

<style>
	header {
		border-bottom: 1px solid var(--border);
		background: var(--surface);
		position: sticky;
		top: 0;
		z-index: 5;
	}
	.bar {
		display: flex;
		align-items: center;
		gap: 1.5rem;
		min-height: 56px;
	}
	.brand {
		font-family: var(--serif);
		font-size: 1.35rem;
		font-weight: 700;
		color: var(--ink);
		text-decoration: none;
	}
	nav {
		display: flex;
		gap: 1rem;
		flex: 1;
	}
	nav a {
		color: var(--muted);
		text-decoration: none;
		padding: 0.5rem 0;
		border-bottom: 2px solid transparent;
	}
	nav a[aria-current='page'] {
		color: var(--ink);
		border-color: var(--accent);
	}
	.who {
		display: flex;
		align-items: center;
		gap: 0.75rem;
		margin-left: auto;
	}
	.name {
		max-width: 12ch;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.small {
		min-height: 36px;
		padding: 0.25rem 0.8rem;
	}
	main {
		padding-block: 1.5rem 4rem;
	}
	.skip:focus {
		position: fixed;
		top: 0.5rem;
		left: 0.5rem;
		width: auto;
		height: auto;
		clip: auto;
		padding: 0.5rem 1rem;
		background: var(--surface);
		z-index: 10;
	}
	@media (max-width: 520px) {
		.name {
			display: none;
		}
		.bar {
			gap: 0.75rem;
		}
		.bar {
			flex-wrap: wrap;
			row-gap: 0;
		}
		nav {
			order: 3;
			flex-basis: 100%;
			gap: 0.25rem 1rem;
			flex-wrap: wrap;
		}
	}
</style>
