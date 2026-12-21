<script lang="ts">
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import SubmitForm from '#lib/components/book/SubmitForm.svelte';
	import { addToLibrary, problem } from '#lib/catalog.js';
	import { dialogs, toasts } from '#lib/ui/overlays.svelte.js';

	type Details = components['schemas']['BookDetails'];

	/** What has become of sharing your own book. */
	let { details, onchange }: { details: Details; onchange: () => void } = $props();

	const sharing = $derived(details.sharing!);
	let open = $state(false);
	let busy = $state(false);

	async function withdraw() {
		const ok = await dialogs.ask({
			title: 'Withdraw the submission?',
			body: 'It leaves the review queue. Your own book isn’t touched.',
			confirm: 'Withdraw'
		});
		if (!ok) return;
		busy = true;
		const res = await server
			.POST('/api/submissions/{id}/withdraw', { params: { path: { id: sharing.book_id! } } })
			.catch(() => null);
		if (!res?.response.ok) toasts.error(problem(res?.error));
		busy = false;
		onchange();
	}

	async function addTheirs() {
		busy = true;
		const added = await addToLibrary(sharing.book_id!);
		if (added) toasts.show('Added the catalog’s copy to your library.');
		else if (added === false) toasts.error('Couldn’t add it.');
		busy = false;
		onchange();
	}
</script>

<section data-testid="sharing">
	<h2>Catalog</h2>
	{#if sharing.state === 'pending'}
		<p>Waiting for an admin to review it.</p>
		<div><button class="btn secondary" disabled={busy} onclick={withdraw}>Withdraw</button></div>
	{:else if sharing.state === 'published'}
		<p>This book is in the catalog. Your own copy stays yours.</p>
		<div><a class="btn secondary" href="/book/{sharing.book_id}">See it in the catalog</a></div>
	{:else if sharing.state === 'already_in_catalog'}
		{#if sharing.book_id}
			<p>This file is already in the catalog.</p>
			<div>
				<a class="btn secondary" href="/book/{sharing.book_id}">See it</a>
				<button class="btn secondary" disabled={busy} onclick={addTheirs}>Add it from the catalog</button>
			</div>
		{:else}
			<p>Someone else’s copy of this file is waiting for review.</p>
		{/if}
	{:else if sharing.state === 'blocked'}
		<p>An admin took this book down{sharing.reason ? `: ${sharing.reason}` : '.'}</p>
		<p class="muted text-sm">It can’t be submitted again.</p>
	{:else}
		{#if sharing.state === 'rejected'}
			<p class="alert">Not accepted: {sharing.reason}</p>
		{:else}
			<p class="muted text-sm">Share a copy with every member. An admin reviews it first.</p>
		{/if}
		{#if open}
			<SubmitForm
				book={details.book}
				oncancel={() => (open = false)}
				onsent={() => {
					open = false;
					toasts.show('Sent for review.');
					onchange();
				}}
			/>
		{:else}
			<div><button class="btn secondary" onclick={() => (open = true)}>Submit to catalog</button></div>
		{/if}
	{/if}
</section>

<style>
	section {
		display: grid;
		gap: var(--space-10);
		padding-top: var(--space-24);
		border-top: 1px solid var(--border);
	}
	h2 {
		margin: 0;
		font-family: var(--sans);
		font-size: var(--text-15);
		font-weight: 600;
		letter-spacing: 0;
	}
	p {
		margin: 0;
	}
	div {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-8);
	}
</style>
