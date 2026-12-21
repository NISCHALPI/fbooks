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
	<nav class="segmented" aria-label="Admin sections">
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
		margin-bottom: var(--space-24);
	}
</style>
