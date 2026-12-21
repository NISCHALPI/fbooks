<script lang="ts">
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import { dialogs } from '#lib/ui/overlays.svelte.js';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import NotebookPen from '@lucide/svelte/icons/notebook-pen';
	import { onMount } from 'svelte';

	type Note = components['schemas']['KeptNote'];

	let notes = $state.raw<Note[] | null>(null);
	let error = $state('');

	onMount(async () => {
		const res = await server.GET('/api/notes').catch(() => null);
		if (res?.data) notes = res.data;
		else error = 'Couldn’t load your notes. Reload the page to try again.';
	});

	// The server sends them book by book.
	const books = $derived.by(() => {
		const out: { title: string; author: string; notes: Note[] }[] = [];
		for (const note of notes ?? []) {
			const author = note.book_author ?? '';
			const last = out.at(-1);
			if (last?.title === note.book_title && last.author === author) last.notes.push(note);
			else out.push({ title: note.book_title, author, notes: [note] });
		}
		return out;
	});

	const where = (n: Note) => n.label || `${Math.round(n.percent)}%`;
	const kinds = { bookmark: 'Bookmark', highlight: 'Highlight', note: 'Note' };

	function download() {
		const lines: string[] = [];
		for (const book of books) {
			lines.push(`# ${book.title}${book.author ? ` — ${book.author}` : ''}`, '');
			for (const n of book.notes) {
				lines.push(`## ${kinds[n.kind]}, ${where(n)}`, '');
				if (n.quote) lines.push(...n.quote.split('\n').map((line) => `> ${line}`), '');
				if (n.note) lines.push(n.note, '');
			}
		}
		const url = URL.createObjectURL(new Blob([lines.join('\n')], { type: 'text/markdown' }));
		const link = document.createElement('a');
		link.href = url;
		link.download = 'fbooks-notes.md';
		link.click();
		URL.revokeObjectURL(url);
	}

	async function remove(note: Note) {
		const ok = await dialogs.ask({
			title: 'Delete this note?',
			body: 'It can’t be recovered.',
			confirm: 'Delete',
			danger: true
		});
		if (!ok) return;
		const res = await server
			.DELETE('/api/notes/{id}', { params: { path: { id: note.id } } })
			.catch(() => null);
		if (res && (res.response.ok || res.response.status === 404))
			notes = (notes ?? []).filter((n) => n.id !== note.id);
		else error = 'That couldn’t be deleted. Try again.';
	}
</script>

<svelte:head><title>Kept notes · fbooks</title></svelte:head>

<p><a href="/library">← Your library</a></p>
<div class="page-head">
	<h1>Kept notes</h1>
	{#if notes?.length}<button class="btn secondary ml-auto" onclick={download}>Export</button>{/if}
</div>
<p class="muted">Your bookmarks, highlights and notes on books you can no longer open.</p>

{#if error}<p class="alert" role="alert">{error}</p>{/if}

{#if notes && notes.length === 0}
	<EmptyState icon={NotebookPen} title="No kept notes" compact>When a book you annotated is removed, your notes on it stay here.</EmptyState>
{/if}

{#each books as book (book.notes[0].id)}
	<section aria-label={book.title}>
		<h2>{book.title}</h2>
		{#if book.author}<p class="muted text-sm">{book.author}</p>{/if}
		<ul>
			{#each book.notes as n (n.id)}
				<li class="card" data-testid="kept-note">
					<div class="min-w-0">
						<div class="muted text-sm">{kinds[n.kind]} · {where(n)}</div>
						{#if n.quote}<p class="quote">{n.quote}</p>{/if}
						{#if n.note}<p class="note">{n.note}</p>{/if}
					</div>
					<button class="btn secondary" onclick={() => remove(n)}>Delete</button>
				</li>
			{/each}
		</ul>
	</section>
{/each}

<style>
	section {
		margin-top: var(--space-32);
		overflow-wrap: anywhere;
	}
	h2 {
		margin: 0;
	}
	ul {
		list-style: none;
		padding: 0;
		display: grid;
		gap: var(--space-8);
	}
	li {
		display: flex;
		align-items: start;
		justify-content: space-between;
		gap: var(--space-16);
		padding: var(--space-12) var(--space-16);
	}
	p {
		margin: var(--space-6) 0 0;
	}
	.quote {
		font-family: var(--serif);
		border-left: 3px solid var(--border);
		padding-left: var(--space-10);
	}
	.note {
		white-space: pre-wrap;
	}
</style>
