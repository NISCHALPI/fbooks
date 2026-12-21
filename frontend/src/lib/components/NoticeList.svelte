<script lang="ts">
	import { sentence, type Notice } from '#lib/notices.svelte.js';
	import { timeAgo } from '#lib/time.js';

	let { notices }: { notices: Notice[] } = $props();
</script>

<ul>
	{#each notices as n (n.id)}
		<li data-testid="notice" class:unread={!n.read}>
			<span>
				{#if n.book_id}<a href="/book/{n.book_id}">{sentence(n)}</a>{:else}{sentence(n)}{/if}
			</span>
			{#if n.reason}<span class="why">Reason: {n.reason}</span>{/if}
			<span class="muted when">{timeAgo(n.created_at)}</span>
		</li>
	{/each}
</ul>

<style>
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: 0.75rem;
	}
	li {
		display: grid;
		gap: 0.15rem;
		overflow-wrap: anywhere;
	}
	.unread > span:first-child {
		font-weight: 600;
	}
	.why {
		font-size: var(--text-14);
		white-space: pre-wrap;
	}
	.when {
		font-size: var(--text-13);
	}
</style>
