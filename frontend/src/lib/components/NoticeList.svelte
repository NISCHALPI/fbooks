<script lang="ts">
	import { sentence, type Notice } from '#lib/notices.svelte.js';
	import { timeAgo } from '#lib/time.js';
	import CircleCheck from '@lucide/svelte/icons/circle-check';
	import CircleX from '@lucide/svelte/icons/circle-x';
	import BookX from '@lucide/svelte/icons/book-x';

	let { notices }: { notices: Notice[] } = $props();

	// Good news, a no, or a book gone: the icon says which before the sentence does.
	function look(kind: Notice['kind']) {
		switch (kind) {
			case 'submission_approved':
			case 'removal_approved':
				return { icon: CircleCheck, tone: 'ok' };
			case 'submission_rejected':
			case 'removal_refused':
				return { icon: CircleX, tone: 'no' };
			default:
				return { icon: BookX, tone: 'gone' };
		}
	}
</script>

<ul>
	{#each notices as n (n.id)}
		{@const { icon: Icon, tone } = look(n.kind)}
		<li data-testid="notice" class:unread={!n.read}>
			<span class="mark {tone}" aria-hidden="true"><Icon size={16} /></span>
			<div class="body">
				<span class="what">
					{#if n.book_id}<a href="/book/{n.book_id}">{sentence(n)}</a>{:else}{sentence(n)}{/if}
				</span>
				{#if n.reason}<span class="why"><span class="sr-only">Reason: </span>{n.reason}</span>{/if}
				<span class="when">
					{#if !n.read}<span class="dot" aria-hidden="true"></span><span class="sr-only">New, </span>{/if}{timeAgo(n.created_at)}
				</span>
			</div>
		</li>
	{/each}
</ul>

<style>
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li {
		display: grid;
		grid-template-columns: auto 1fr;
		gap: var(--space-12);
		padding-block: var(--space-12);
		overflow-wrap: anywhere;
	}
	li + li {
		border-top: 1px solid var(--border);
	}
	li:first-child {
		padding-top: 0;
	}
	li:last-child {
		padding-bottom: 0;
	}
	.mark {
		display: grid;
		place-items: center;
		width: 2rem;
		height: 2rem;
		border-radius: 50%;
		background: var(--sunken);
		color: var(--muted);
	}
	.mark.ok {
		background: var(--accent-soft);
		color: var(--accent);
	}
	.mark.no {
		background: color-mix(in srgb, var(--danger) 10%, transparent);
		color: var(--danger);
	}
	.body {
		display: grid;
		gap: var(--space-4);
		min-width: 0;
		padding-top: var(--space-4);
	}
	.what a {
		color: inherit;
	}
	.unread .what {
		font-weight: 600;
	}
	.why {
		font-size: var(--text-14);
		color: var(--muted);
		white-space: pre-wrap;
		border-left: 2px solid var(--border-strong);
		padding-left: var(--space-10);
	}
	.when {
		display: flex;
		align-items: center;
		gap: var(--space-6);
		font-size: var(--text-13);
		color: var(--muted);
	}
	.dot {
		width: 0.4rem;
		height: 0.4rem;
		border-radius: 50%;
		background: var(--accent);
	}
</style>
