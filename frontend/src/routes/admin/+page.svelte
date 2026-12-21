<script lang="ts">
	import { page } from '$app/state';
	import Invites from '#lib/components/admin/Invites.svelte';
	import Members from '#lib/components/admin/Members.svelte';
	import Reports from '#lib/components/admin/Reports.svelte';
	import Review from '#lib/components/admin/Review.svelte';
	import Tags from '#lib/components/admin/Tags.svelte';
	import Removed from '#lib/components/admin/Removed.svelte';
	import History from '#lib/components/admin/History.svelte';
	import { session } from '#lib/session.svelte.js';

	const tabs = [
		{ id: 'invites', label: 'Invites', view: Invites },
		{ id: 'members', label: 'Members', view: Members },
		{ id: 'review', label: 'Review', view: Review },
		{ id: 'reports', label: 'Reports', view: Reports },
		{ id: 'tags', label: 'Tags', view: Tags },
		{ id: 'removed', label: 'Removed', view: Removed },
		{ id: 'history', label: 'History', view: History }
	];
	const tab = $derived(tabs.find((t) => t.id === page.url.searchParams.get('tab')) ?? tabs[0]);
</script>

<svelte:head><title>Admin · fbooks</title></svelte:head>

{#if !session.isAdmin}
	<h1>Page not found</h1>
	<p><a href="/library">Back to your library</a></p>
{:else}
	<div class="page-head"><h1>Admin</h1></div>
	<nav aria-label="Admin sections">
		{#each tabs as t (t.id)}
			<a href="/admin?tab={t.id}" aria-current={t === tab ? 'page' : undefined}>{t.label}</a>
		{/each}
	</nav>
	{#key tab.id}
		<tab.view />
	{/key}
{/if}

<style>
	nav {
		display: flex;
		gap: 0.25rem;
		flex-wrap: wrap;
		width: fit-content;
		max-width: 100%;
		padding: 0.25rem;
		margin-bottom: 1.5rem;
		border-radius: 10px;
		background: var(--sunken);
		border: 1px solid var(--border);
	}
	a {
		padding: 0.4rem 0.9rem;
		border-radius: 7px;
		color: var(--muted);
		font-size: 0.9rem;
		font-weight: 500;
		text-decoration: none;
		transition:
			background-color 0.12s,
			color 0.12s;
	}
	a:hover {
		color: var(--ink);
	}
	a[aria-current='page'] {
		background: var(--surface);
		color: var(--ink);
		box-shadow: 0 1px 2px rgb(0 0 0 / 0.08);
	}
</style>
