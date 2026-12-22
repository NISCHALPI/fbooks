<script lang="ts">
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import BookCover from '#lib/components/BookCover.svelte';
	import { typeLabel } from '#lib/documentTypes.js';
	import { formatBytes } from '#lib/errors.js';
	import { filterUrl, label, type Tag } from '#lib/tags.js';
	import X from '@lucide/svelte/icons/x';
	import BookOpen from '@lucide/svelte/icons/book-open';
	import Plus from '@lucide/svelte/icons/plus';
	import Check from '@lucide/svelte/icons/check';

	type Item = components['schemas']['CatalogItem'];

	let {
		item,
		tags,
		owned,
		adding,
		onadd,
		onclose
	}: {
		item: Item | null;
		tags: Tag[];
		owned: boolean;
		adding: boolean;
		onadd: (item: Item) => void;
		onclose: () => void;
	} = $props();

	let dialog = $state<HTMLDialogElement>();
	let bookTags = $state.raw<string[] | null>(null);
	let request = 0;

	$effect(() => {
		if (!dialog) return;
		if (item && !dialog.open) dialog.showModal();
		else if (!item && dialog.open) dialog.close();
	});

	// The catalog list doesn't carry tags; fetch them when a book is opened.
	$effect(() => {
		const id = item?.book.id;
		bookTags = null;
		if (!id) return;
		const mine = ++request;
		void server
			.GET('/api/books/{id}', { params: { path: { id } } })
			.then((r) => {
				if (mine === request) bookTags = r.data?.catalog?.tags ?? [];
			})
			.catch(() => {
				if (mine === request) bookTags = [];
			});
	});

	const published = $derived(
		item ? new Date(item.book.created_at).toLocaleDateString(undefined, { month: 'short', year: 'numeric' }) : ''
	);
</script>

<dialog
	bind:this={dialog}
	class="preview"
	aria-labelledby="preview-title"
	onclose={onclose}
	onclick={(e) => {
		if (e.target === dialog) dialog?.close(); // a click on the backdrop
	}}
>
	{#if item}
		{@const b = item.book}
		<div class="panel">
			<div class="grip" aria-hidden="true"></div>
			<button class="icon-btn close" onclick={() => dialog?.close()} aria-label="Close preview"><X size={19} /></button>
			<div class="top">
				<div class="w-28 flex-none sm:w-32">
					<BookCover id={b.id} title={b.title} author={b.author} hasCover={b.has_cover} format={b.format} type={b.document_type} />
				</div>
				<div class="min-w-0">
					<h2 id="preview-title">{b.title}</h2>
					<p class="author">{b.author ?? 'Unknown author'}</p>
				</div>
			</div>

			<div class="facts">
				{#if owned}<span class="chip in-lib"><Check size={13} strokeWidth={3} /> In your library</span>{/if}
				{#if b.document_type}<span class="chip">{typeLabel(b.document_type)}</span>{/if}
				<span class="chip">{b.format.toUpperCase()}</span>
				<span class="chip">{formatBytes(b.size_bytes)}</span>
				{#if b.language}<span class="chip">{b.language}</span>{/if}
				<span class="chip">{item.readers} {item.readers === 1 ? 'reader' : 'readers'}</span>
				<span class="chip">Shared {published}</span>
			</div>

			<div class="actions">
				{#if owned}
					<a class="btn" href="/read/{b.id}"><BookOpen size={18} /> Read</a>
				{:else}
					<button class="btn" disabled={adding} onclick={() => onadd(item)}>
						<Plus size={18} />{adding ? 'Adding…' : 'Add to my library'}
					</button>
				{/if}
				<a class="btn secondary" href="/book/{b.id}">Open details</a>
			</div>

			{#if b.description}
				<p class="description">{b.description}</p>
			{/if}

			<div class="tag-row" aria-live="polite">
				{#if bookTags === null}
					<span class="skeleton h-7 w-24 rounded-full"></span>
					<span class="skeleton h-7 w-16 rounded-full"></span>
				{:else}
					{#each bookTags as id (id)}
						{#if tags.some((t) => t.id === id)}
							<a class="chip" href={filterUrl('/catalog', tags, [id])} onclick={() => dialog?.close()}>{label(tags, id)}</a>
						{/if}
					{/each}
				{/if}
			</div>
		</div>
	{/if}
</dialog>

<style>
	.preview {
		margin: 0 0 0 auto;
		padding: 0;
		border: 0;
		width: min(28rem, 100%);
		max-width: 100%;
		height: 100dvh;
		max-height: 100dvh;
		background: var(--surface);
		color: var(--ink);
		box-shadow: -12px 0 40px rgb(0 0 0 / 0.18);
		overscroll-behavior: contain;
	}
	.preview[open] {
		animation: slide-in 0.24s cubic-bezier(0.2, 0.8, 0.2, 1);
	}
	.preview::backdrop {
		background: rgb(20 18 15 / 0.35);
		animation: fade 0.2s;
	}
	.panel {
		position: relative;
		display: grid;
		gap: var(--space-20);
		padding: var(--space-24) var(--space-24) calc(var(--space-24) + env(safe-area-inset-bottom));
	}
	.grip {
		display: none;
	}
	.close {
		position: absolute;
		top: 0.75rem;
		right: 0.75rem;
	}
	.top {
		display: flex;
		gap: var(--space-16);
		align-items: end;
		padding-right: var(--space-32);
	}
	h2 {
		margin: 0;
		font-family: var(--serif);
		font-size: var(--text-20);
		line-height: 1.2;
		text-wrap: balance;
	}
	.author {
		margin: var(--space-6) 0 0;
		color: var(--muted);
		overflow-wrap: anywhere;
	}
	.facts,
	.tag-row {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-6);
	}
	.tag-row:empty {
		display: none;
	}
	/* Two buttons of equal width, one above the other when the panel is very narrow. */
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-10);
	}
	.actions > * {
		flex: 1 1 10rem;
	}
	.in-lib {
		background: var(--accent-soft);
		border-color: transparent;
		color: var(--accent);
		font-weight: 600;
	}
	.description {
		margin: 0;
		padding-top: var(--space-16);
		border-top: 1px solid var(--border);
		line-height: 1.6;
		white-space: pre-line;
		overflow-wrap: anywhere;
		max-width: 65ch;
	}
	/* Phones: a bottom sheet instead of a side panel. */
	@media (max-width: 640px) {
		.preview {
			margin: auto 0 0;
			width: 100%;
			height: auto;
			max-height: 88dvh;
			border-radius: 18px 18px 0 0;
			box-shadow: 0 -12px 40px rgb(0 0 0 / 0.2);
		}
		.preview[open] {
			animation-name: slide-up;
		}
		.panel {
			padding-top: var(--space-28);
		}
		.grip {
			display: block;
			position: absolute;
			top: 0.55rem;
			left: 50%;
			translate: -50% 0;
			width: 2.5rem;
			height: 4px;
			border-radius: 2px;
			background: var(--border-strong);
		}
	}
	@keyframes slide-in {
		from {
			translate: 100% 0;
		}
	}
	@keyframes slide-up {
		from {
			translate: 0 100%;
		}
	}
	@keyframes fade {
		from {
			opacity: 0;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.preview[open],
		.preview::backdrop {
			animation: none;
		}
	}
</style>
