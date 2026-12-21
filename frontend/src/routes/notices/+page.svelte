<script lang="ts">
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Inbox from '@lucide/svelte/icons/inbox';
	import NoticeList from '#lib/components/NoticeList.svelte';
	import { inbox } from '#lib/notices.svelte.js';
	import { onMount } from 'svelte';

	let loaded = $state(false);
	// What was unread when the page opened stays bold while it is being read.
	let shown = $state.raw<typeof inbox.items>([]);

	onMount(async () => {
		await inbox.load();
		shown = inbox.items;
		loaded = true;
		await inbox.read(shown.filter((n) => !n.read).map((n) => n.id));
	});
</script>

<svelte:head><title>Notices · fbooks</title></svelte:head>

<div class="page-head"><h1>Notices</h1></div>

{#if shown.length}
	<div class="card p-4"><NoticeList notices={shown} /></div>
{:else if loaded}
	<EmptyState icon={Inbox} title="Nothing to tell you" compact>
		News about books you submit, and anything an admin removes, shows up here.
	</EmptyState>
{/if}
