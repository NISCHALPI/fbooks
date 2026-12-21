<script lang="ts" module>
	// Opened with "?" anywhere, or from the profile menu.
	export const shortcuts = $state({ open: false });
</script>

<script lang="ts">
	import X from '@lucide/svelte/icons/x';

	const mod = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘' : 'Ctrl';
	const groups: { name: string; keys: [string[], string][] }[] = [
		{
			name: 'Anywhere',
			keys: [
				[[mod, 'K'], 'Search books and jump to a page'],
				[['/'], 'Focus this page’s search box'],
				[['?'], 'Show these shortcuts'],
				[['Esc'], 'Close a menu, dialog or panel']
			]
		},
		{
			name: 'In menus and search results',
			keys: [
				[['↑', '↓'], 'Move'],
				[['Enter'], 'Choose']
			]
		},
		{
			name: 'While reading',
			keys: [
				[['←', '→'], 'Previous or next page'],
				[['Space'], 'Next page (Shift for previous)'],
				[['T'], 'Contents'],
				[['/'], 'Search in the book'],
				[['G'], 'Go to a page or percentage'],
				[['B'], 'Bookmark this page'],
				[['M'], 'Bookmarks and highlights'],
				[['S'], 'Display settings'],
				[['+', '−'], 'Larger or smaller text'],
				[['F'], 'Full screen'],
				[['H'], 'Hide or show the toolbars']
			]
		}
	];

	let el = $state<HTMLDialogElement>();
	$effect(() => {
		if (!el) return;
		if (shortcuts.open && !el.open) el.showModal();
		else if (!shortcuts.open && el.open) el.close();
	});
</script>

<dialog
	bind:this={el}
	class="help-dialog"
	aria-labelledby="shortcuts-title"
	onclose={() => (shortcuts.open = false)}
	onclick={(e) => {
		if (e.target === el) shortcuts.open = false;
	}}
>
	<div class="inner">
		<div class="flex items-center">
			<h2 id="shortcuts-title">Keyboard shortcuts</h2>
			<button class="icon-btn ml-auto" onclick={() => (shortcuts.open = false)} aria-label="Close"><X size={18} /></button>
		</div>
		{#each groups as g (g.name)}
			<section>
				<h3>{g.name}</h3>
				<dl>
					{#each g.keys as [keys, what] (what)}
						<div class="row">
							<dt>{what}</dt>
							<dd>{#each keys as k (k)}<kbd>{k}</kbd>{/each}</dd>
						</div>
					{/each}
				</dl>
			</section>
		{/each}
	</div>
</dialog>

<style>
	.help-dialog {
		margin: auto;
		padding: 0;
		width: min(30rem, calc(100% - 2rem));
		max-height: 85dvh;
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		background: var(--surface);
		color: var(--ink);
		box-shadow: var(--shadow-3);
	}
	.help-dialog[open] {
		animation: pop 0.16s ease-out;
	}
	.help-dialog::backdrop {
		background: rgb(20 18 15 / 0.4);
	}
	.inner {
		padding: var(--space-20) var(--space-24) var(--space-24);
	}
	h2 {
		margin: 0;
		font-size: var(--text-18);
	}
	section {
		margin-top: var(--space-16);
	}
	h3 {
		margin: 0 0 var(--space-6);
		font-family: var(--sans);
		font-size: var(--text-12);
		font-weight: 600;
		color: var(--muted);
	}
	dl {
		margin: 0;
	}
	.row {
		display: flex;
		align-items: center;
		gap: var(--space-16);
		padding: var(--space-8) 0;
		border-bottom: 1px solid var(--border);
	}
	.row:last-child {
		border-bottom: 0;
	}
	dt {
		flex: 1;
		font-size: var(--text-14);
	}
	dd {
		margin: 0;
		display: flex;
		gap: var(--space-4);
	}
	kbd {
		display: inline-grid;
		place-items: center;
		min-width: 1.6rem;
		height: 1.6rem;
		padding: 0 var(--space-6);
		border: 1px solid var(--border-strong);
		border-bottom-width: 2px;
		border-radius: var(--radius-sm);
		background: var(--sunken);
		font: inherit;
		font-size: var(--text-12);
		font-weight: 600;
	}
	@keyframes pop {
		from {
			opacity: 0;
			scale: 0.96;
		}
	}
</style>
