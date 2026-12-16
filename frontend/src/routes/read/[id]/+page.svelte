<script lang="ts">
	import { api } from '#lib/api/client.js';
	import type { components } from '#lib/api/schema.js';
	import Reader from '#lib/components/Reader.svelte';
	import { page } from '$app/state';
	import { onMount } from 'svelte';

	type Book = components['schemas']['BookOut'];

	const id = $derived(page.params.id ?? '');
	let book = $state<Book | null>(null);
	let missing = $state(false);

	onMount(async () => {
		const { data } = await api.GET('/api/books/{book_id}', { params: { path: { book_id: id } } });
		if (data) book = data;
		else missing = true;
	});
</script>

<svelte:head><title>{book ? `${book.title} · fbooks` : 'Reading · fbooks'}</title></svelte:head>

{#if missing}
	<h1>Book not found</h1>
	<p class="muted">It may have been removed, or it isn’t in your library.</p>
	<a class="btn" href="/library">Back to your library</a>
{:else if book}
	{#key book.id}
		<Reader {book} />
	{/key}
{:else}
	<p class="muted" aria-live="polite">Opening…</p>
{/if}
