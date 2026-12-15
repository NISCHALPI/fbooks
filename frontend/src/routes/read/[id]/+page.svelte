<script lang="ts">
	import { api } from '#lib/api/client.js';
	import { page } from '$app/state';
	import { onMount } from 'svelte';

	const id = $derived(page.params.id ?? '');
	let title = $state('');
	let missing = $state(false);

	onMount(async () => {
		const { data } = await api.GET('/api/books/{book_id}', { params: { path: { book_id: id } } });
		if (data) title = data.title;
		else missing = true;
	});
</script>

<!-- Placeholder: the in-browser reader (PDF.js / epub.js) is the next phase. -->
{#if missing}
	<h1>Book not found</h1>
	<a href="/library">Back to your library</a>
{:else}
	<h1>{title}</h1>
	<p class="muted">The in-browser reader is coming in the next step.</p>
	<p><a class="btn secondary" href="/api/books/{id}/file" data-sveltekit-reload>Open the original file</a></p>
{/if}
