<script lang="ts">
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import { fullDate } from '#lib/time.js';
	import { onMount } from 'svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import ScrollText from '@lucide/svelte/icons/scroll-text';

	type Entry = components['schemas']['HistoryEntry'];

	const WHAT: Record<string, string> = {
		submitted: 'submitted',
		withdrawn: 'withdrew',
		approved: 'accepted',
		rejected: 'rejected',
		removal_requested: 'asked to remove',
		removal_refused: 'refused to remove',
		removal_approved: 'agreed to remove',
		removed: 'removed',
		restored: 'restored',
		taken_down: 'took down',
		details_edited: 'edited',
		downloads_turned_off: 'made read-only',
		downloads_turned_on: 'allowed downloads of',
		personal_book_removed: 'removed the personal book',
		account_soft_deleted: 'removed',
		account_deletion_undone: 'brought back',
		account_hard_deleted: 'deleted the account of',
		account_self_deleted: 'deleted their own account',
		// Done by fbooks itself, when the download time ran out.
		account_purged: 'deleted the account of'
	};

	let entries = $state.raw<Entry[]>([]);
	let more = $state(false);
	let loaded = $state(false);
	let error = $state('');

	async function load() {
		const before = entries.at(-1)?.id;
		const res = await server
			.GET('/api/admin/history', { params: { query: { before } } })
			.catch(() => null);
		if (res?.data) {
			entries = [...entries, ...res.data.entries];
			more = res.data.more;
			loaded = true;
		} else error = 'Couldn’t load the history.';
	}
	onMount(() => void load());

	/** Whose book or account it was, when that isn't the person who did it. */
	const whose = (e: Entry) => {
		if (e.event === 'account_self_deleted') return null;
		if (e.event.startsWith('account_')) return e.subject_name;
		return e.subject_name && e.subject_name !== e.actor_name ? e.subject_name : null;
	};
</script>

{#if error}<p class="alert" role="alert">{error}</p>{/if}
{#if loaded && !entries.length}
	<EmptyState icon={ScrollText} title="Nothing has happened yet" compact>Admin actions are recorded here.</EmptyState>
{/if}

<ul>
	{#each entries as e (e.id)}
		<li data-testid="history">
			<div>
				<strong>{e.actor_name}</strong>
				{WHAT[e.event] ?? e.event}
				{#if e.book_title}
					“{e.book_title}”{#if whose(e)}&nbsp;(from {whose(e)}){/if}
				{:else if whose(e)}
					{whose(e)}
				{/if}
			</div>
			{#if e.reason}<div class="muted small">Reason: {e.reason}</div>{/if}
			<div class="muted small">{fullDate(e.happened_at)}</div>
		</li>
	{/each}
</ul>

{#if more}
	<button class="btn secondary" onclick={load}>Show older</button>
{/if}

<style>
	ul {
		list-style: none;
		padding: 0;
		margin: 0 0 var(--space-16);
	}
	li {
		padding: var(--space-10) 0;
		border-bottom: 1px solid var(--border);
		overflow-wrap: anywhere;
	}
	.small {
		font-size: var(--text-14);
	}
</style>
