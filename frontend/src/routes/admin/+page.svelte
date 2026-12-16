<script lang="ts">
	import { page } from '$app/state';
	import Invites from '#lib/components/admin/Invites.svelte';
	import Members from '#lib/components/admin/Members.svelte';
	import Reports from '#lib/components/admin/Reports.svelte';
	import Review from '#lib/components/admin/Review.svelte';
	import Tags from '#lib/components/admin/Tags.svelte';
	import { session } from '#lib/session.svelte.js';

	const tabs = [
		{ id: 'invites', label: 'Invites', view: Invites },
		{ id: 'members', label: 'Members', view: Members },
		{ id: 'review', label: 'Review', view: Review },
		{ id: 'reports', label: 'Reports', view: Reports },
		{ id: 'tags', label: 'Tags', view: Tags }
	];
	const tab = $derived(tabs.find((t) => t.id === page.url.searchParams.get('tab')) ?? tabs[0]);
</script>

<svelte:head><title>Admin · fbooks</title></svelte:head>

{#if session.user?.role !== 'admin'}
	<h1>Page not found</h1>
	<p><a href="/library">Back to your library</a></p>
{:else}
	<h1>Admin</h1>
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
		gap: 0.25rem 1.25rem;
		flex-wrap: wrap;
		border-bottom: 1px solid var(--border);
		margin-bottom: 1.25rem;
	}
	a {
		color: var(--muted);
		text-decoration: none;
		padding: 0.5rem 0;
		border-bottom: 2px solid transparent;
	}
	a[aria-current='page'] {
		color: var(--ink);
		border-color: var(--accent);
	}
</style>
