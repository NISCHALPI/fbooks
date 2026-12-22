<script lang="ts">
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import Reader from '#lib/components/Reader.svelte';
	import { session } from '#lib/session.svelte.js';
	import { page } from '$app/state';
	import { onMount } from 'svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import CloudOff from '@lucide/svelte/icons/cloud-off';
	import BookX from '@lucide/svelte/icons/book-x';

	type Book = components['schemas']['Book'];

	const id = $derived(page.params.id ?? '');
	let book = $state<Book | null>(null);
	let missing = $state(false);
	let failed = $state(false);

	async function load() {
		failed = false;
		const res = await server.GET('/api/books/{id}', { params: { path: { id } } }).catch(() => null);
		const status = res?.response.status;
		if (res?.data) book = res.data.book;
		else if (status === 401) window.location.assign('/login'); // the sign-in ran out
		// Not there, or not an id at all.
		else if (status === 404 || status === 400) missing = true;
		else failed = true;
	}
	onMount(load);
</script>

<svelte:head><title>{book ? `${book.title} · fbooks` : 'Reading · fbooks'}</title></svelte:head>

{#if missing}
	<div class="screen">
		<EmptyState icon={BookX} title="Book not found">
			It may have been removed, or it isn’t in your library.
			{#snippet actions()}<a class="btn" href="/library">Back to your library</a>{/snippet}
		</EmptyState>
	</div>
{:else if failed}
	<div class="screen">
		<EmptyState icon={CloudOff} title="Couldn’t open this book" tone="error">
			Check your connection, then try again.
			{#snippet actions()}
				<button class="btn" onclick={load}>Try again</button>
				<a class="btn secondary" href="/library">Back to your library</a>
			{/snippet}
		</EmptyState>
	</div>
{:else if book}
	{#key book.id}
		<Reader {book} userId={session.user!.id} />
	{/key}
{:else}
	<div class="screen" aria-live="polite">
		<span class="loading-bar late" aria-hidden="true"></span>
		<span class="sr-only">Opening…</span>
	</div>
{/if}

<style>
	/* The reader has no app chrome around it; these fill the screen the same way it does. */
	.screen {
		position: fixed;
		inset: 0;
		display: grid;
		place-content: center;
		padding: var(--space-16);
		background: var(--bg);
	}
	.late {
		animation: appear-late 0.3s ease-out 0.4s both;
	}
</style>
