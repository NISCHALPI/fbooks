<script lang="ts" module>
	// Opened from the sidebar button, the top bar, or Ctrl/Cmd+K.
	export const palette = $state({ open: false });
</script>

<script lang="ts">
	import { goto } from '$app/navigation';
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import { session } from '#lib/session.svelte.js';
	import { theme } from '#lib/theme.svelte.js';
	import type { Component } from 'svelte';
	import SearchIcon from '@lucide/svelte/icons/search';
	import LibraryBig from '@lucide/svelte/icons/library-big';
	import Compass from '@lucide/svelte/icons/compass';
	import Upload from '@lucide/svelte/icons/upload';
	import ChartColumn from '@lucide/svelte/icons/chart-no-axes-column';
	import ShieldCheck from '@lucide/svelte/icons/shield-check';
	import SunMoon from '@lucide/svelte/icons/sun-moon';
	import BookOpen from '@lucide/svelte/icons/book-open';
	import Book from '@lucide/svelte/icons/book';
	import Tags from '@lucide/svelte/icons/tags';
	import CornerDownLeft from '@lucide/svelte/icons/corner-down-left';
	import Keyboard from '@lucide/svelte/icons/keyboard';
	import { shortcuts } from '#lib/components/ShortcutsHelp.svelte';

	type BookOut = components['schemas']['Book'];
	type Entry = {
		id: string;
		group: string;
		label: string;
		hint?: string;
		icon: Component<{ size?: number; strokeWidth?: number }>;
		run: () => void;
	};

	let dialog = $state<HTMLDialogElement>();
	let input = $state<HTMLInputElement>();
	let query = $state('');
	let active = $state(0);
	let reading = $state.raw<BookOut[]>([]);
	let mine = $state.raw<BookOut[]>([]);
	let shared = $state.raw<components['schemas']['CatalogItem'][]>([]);
	let searching = $state(false);
	let request = 0;
	let timer: ReturnType<typeof setTimeout>;

	const to = (href: string) => () => void goto(href);
	const pages = $derived<Entry[]>([
		{ id: 'p-library', group: 'Go to', label: 'Library', icon: LibraryBig, run: to('/library') },
		{ id: 'p-catalog', group: 'Go to', label: 'Catalog', icon: Compass, run: to('/catalog') },
		{ id: 'p-upload', group: 'Go to', label: 'Upload books', icon: Upload, run: to('/upload') },
		{ id: 'p-stats', group: 'Go to', label: 'Reading stats', icon: ChartColumn, run: to('/stats') },
		{ id: 'p-tags', group: 'Go to', label: 'Manage my tags', icon: Tags, run: to('/library/tags') },
		...(session.isAdmin
			? [{ id: 'p-admin', group: 'Go to', label: 'Admin', icon: ShieldCheck, run: to('/admin') }]
			: []),
		{
			id: 'a-keys',
			group: 'Settings',
			label: 'Keyboard shortcuts',
			hint: '?',
			icon: Keyboard,
			run: () => (shortcuts.open = true)
		},
		{
			id: 'a-theme',
			group: 'Settings',
			label: 'Change theme',
			hint: theme.value === 'system' ? 'System' : theme.value === 'light' ? 'Light' : 'Dark',
			icon: SunMoon,
			run: () => theme.cycle()
		}
	]);

	const entries = $derived.by<Entry[]>(() => {
		const q = query.trim().toLowerCase();
		if (!q) {
			return [
				...reading.map((b) => ({
					id: `r-${b.id}`,
					group: 'Continue reading',
					label: b.title,
					hint: `${Math.round(b.progress_percent ?? 0)}%`,
					icon: BookOpen,
					run: to(`/read/${b.id}`)
				})),
				...pages
			];
		}
		return [
			...mine.map((b) => ({
				id: `m-${b.id}`,
				group: 'Your library',
				label: b.title,
				hint: b.author ?? undefined,
				icon: BookOpen,
				run: to(`/read/${b.id}`)
			})),
			...shared
				.filter((i) => !i.book.in_library)
				.map((i) => ({
					id: `c-${i.book.id}`,
					group: 'Catalog',
					label: i.book.title,
					hint: i.book.author ?? undefined,
					icon: Book,
					run: to(`/book/${i.book.id}`)
				})),
			...pages.filter((p) => p.label.toLowerCase().includes(q))
		];
	});

	const groups = $derived(
		entries.reduce<{ name: string; items: { entry: Entry; index: number }[] }[]>((out, entry, index) => {
			const last = out.at(-1);
			if (last?.name === entry.group) last.items.push({ entry, index });
			else out.push({ name: entry.group, items: [{ entry, index }] });
			return out;
		}, [])
	);

	$effect(() => {
		if (!dialog) return;
		if (palette.open && !dialog.open) {
			query = '';
			mine = [];
			shared = [];
			active = 0;
			dialog.showModal();
			input?.focus();
			void server
				.GET('/api/books', { params: { query: { reading: true, sort: 'recent', limit: 3 } } })
				.then((r) => (reading = r.data?.items ?? []))
				.catch(() => {});
		} else if (!palette.open && dialog.open) dialog.close();
	});

	function onInput() {
		active = 0;
		clearTimeout(timer);
		const q = query.trim();
		const mineReq = ++request;
		if (!q) {
			searching = false;
			mine = [];
			shared = [];
			return;
		}
		searching = true;
		timer = setTimeout(async () => {
			const [a, b] = await Promise.all([
				server.GET('/api/books', { params: { query: { q, limit: 6 } } }).catch(() => null),
				server.GET('/api/catalog', { params: { query: { q, limit: 6 } } }).catch(() => null)
			]);
			if (mineReq !== request) return; // typing moved on
			mine = a?.data?.items ?? [];
			shared = b?.data?.items ?? [];
			searching = false;
		}, 150);
	}

	function choose(entry: Entry | undefined) {
		if (!entry) return;
		palette.open = false;
		entry.run();
	}

	function onKeydown(e: KeyboardEvent) {
		const n = entries.length;
		if (e.key === 'ArrowDown' && n) {
			e.preventDefault();
			active = (active + 1) % n;
		} else if (e.key === 'ArrowUp' && n) {
			e.preventDefault();
			active = (active - 1 + n) % n;
		} else if (e.key === 'Enter') {
			e.preventDefault();
			choose(entries[active]);
		}
	}

	$effect(() => {
		// Keep the highlighted row in view while arrowing through a long list.
		void active;
		dialog?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: 'nearest' });
	});

	function onGlobalKey(e: KeyboardEvent) {
		if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
			e.preventDefault();
			palette.open = !palette.open;
			return;
		}
		// "/" jumps to the page's own search box, or opens the palette where there is none.
		const target = e.target as HTMLElement | null;
		const typing = target?.closest('input, textarea, select, [contenteditable="true"]');
		if (e.key === '?' && !typing && !e.metaKey && !e.ctrlKey && !palette.open) {
			e.preventDefault();
			shortcuts.open = !shortcuts.open;
			return;
		}
		if (e.key === '/' && !typing && !e.metaKey && !e.ctrlKey && !e.altKey && !palette.open) {
			e.preventDefault();
			const box = document.querySelector<HTMLInputElement>('main input[type="search"]');
			if (box) box.focus();
			else palette.open = true;
		}
	}
</script>

<svelte:window onkeydown={onGlobalKey} />

<dialog
	bind:this={dialog}
	class="palette"
	aria-label="Search and go"
	onclose={() => (palette.open = false)}
	onclick={(e) => {
		if (e.target === dialog) palette.open = false;
	}}
>
	<div class="box">
		<label class="field">
			<SearchIcon size={18} aria-hidden="true" />
			<input
				bind:this={input}
				bind:value={query}
				oninput={onInput}
				onkeydown={onKeydown}
				type="text"
				placeholder="Search books or jump to a page"
				aria-label="Search books or jump to a page"
				role="combobox"
				aria-expanded="true"
				aria-controls="palette-list"
				aria-activedescendant={entries[active] ? `palette-${entries[active].id}` : undefined}
				autocomplete="off"
				spellcheck="false"
			/>
			<kbd>Esc</kbd>
		</label>

		<div class="list" id="palette-list" role="listbox" aria-label="Results">
			{#each groups as g (g.name)}
				<div class="group" role="presentation">{g.name}</div>
				{#each g.items as { entry, index } (entry.id)}
					<div
						id="palette-{entry.id}"
						class="row"
						class:active={index === active}
						role="option"
						tabindex="-1"
						aria-selected={index === active}
						data-index={index}
						onclick={() => choose(entry)}
						onkeydown={() => {}}
						onpointermove={() => (active = index)}
					>
						<entry.icon size={17} strokeWidth={1.9} />
						<span class="label">{entry.label}</span>
						{#if entry.hint}<span class="hint">{entry.hint}</span>{/if}
						{#if index === active}<CornerDownLeft size={15} class="enter" aria-hidden="true" />{/if}
					</div>
				{/each}
			{:else}
				<p class="empty">{searching ? 'Searching…' : `Nothing matches “${query.trim()}”.`}</p>
			{/each}
		</div>

		<div class="foot" aria-hidden="true">
			<span><kbd>↑</kbd><kbd>↓</kbd> move</span>
			<span><kbd>↵</kbd> open</span>
			<span><kbd>/</kbd> search this page</span>
		</div>
	</div>
</dialog>

<style>
	.palette {
		margin: min(12vh, 7rem) auto auto;
		padding: 0;
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		width: min(36rem, calc(100% - 1.5rem));
		max-height: min(32rem, 80dvh);
		background: var(--surface);
		color: var(--ink);
		box-shadow: 0 24px 60px rgb(0 0 0 / 0.28);
		overflow: hidden;
	}
	.palette[open] {
		animation: rise 0.16s ease-out;
	}
	.palette::backdrop {
		background: rgb(20 18 15 / 0.3);
		backdrop-filter: blur(2px);
	}
	.box {
		display: flex;
		flex-direction: column;
		max-height: inherit;
	}
	.field {
		display: flex;
		align-items: center;
		gap: var(--space-10);
		padding: 0 var(--space-14);
		border-bottom: 1px solid var(--border);
		color: var(--muted);
	}
	.field input {
		flex: 1;
		min-width: 0;
		border: 0;
		background: transparent;
		box-shadow: none;
		outline: none;
		padding: 0;
		height: 3.25rem;
		font-size: var(--text-16);
		color: var(--ink);
	}
	.list {
		overflow-y: auto;
		padding: var(--space-6);
		flex: 1;
	}
	.group {
		padding: var(--space-10) var(--space-10) var(--space-6);
		font-size: var(--text-12);
		font-weight: 600;
		color: var(--muted);
	}
	.row {
		display: flex;
		align-items: center;
		gap: var(--space-12);
		min-height: 2.6rem;
		padding: 0 var(--space-10);
		border-radius: var(--radius);
		cursor: pointer;
		color: var(--ink);
	}
	.row :global(svg) {
		flex: none;
		color: var(--muted);
	}
	.row.active {
		background: var(--sunken);
	}
	.row.active :global(svg) {
		color: var(--accent);
	}
	.label {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.hint {
		margin-left: auto;
		flex: none;
		max-width: 40%;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: var(--text-13);
		color: var(--muted);
	}
	.row :global(.enter) {
		margin-left: var(--space-4);
	}
	.row:not(:has(.hint)) :global(.enter) {
		margin-left: auto;
	}
	.empty {
		margin: 0;
		padding: var(--space-24) var(--space-12);
		text-align: center;
		color: var(--muted);
		font-size: var(--text-14);
	}
	.foot {
		display: flex;
		gap: var(--space-16);
		padding: var(--space-8) var(--space-14);
		border-top: 1px solid var(--border);
		font-size: var(--text-12);
		color: var(--muted);
	}
	kbd {
		display: inline-grid;
		place-items: center;
		min-width: 1.35rem;
		height: 1.35rem;
		padding: 0 var(--space-6);
		margin-right: var(--space-2);
		border-radius: var(--radius-xs);
		border: 1px solid var(--border);
		background: var(--sunken);
		font: inherit;
		font-size: var(--text-11);
		color: var(--muted);
	}
	@media (max-width: 640px) {
		.foot {
			display: none;
		}
		.palette {
			margin-top: var(--space-12);
		}
	}
	@keyframes rise {
		from {
			opacity: 0;
			translate: 0 -0.5rem;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.palette[open] {
			animation: none;
		}
	}
</style>
