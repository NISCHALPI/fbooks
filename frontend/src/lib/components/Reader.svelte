<script lang="ts">
	import { tip } from '#lib/ui/tooltip.js';
	import { dialogs } from '#lib/ui/overlays.svelte.js';
	import type { components } from '#lib/api/server-schema.js';
	import MarksList from '#lib/components/MarksList.svelte';
	import SearchPanel from '#lib/components/SearchPanel.svelte';
	import { Annotations } from '#lib/reader/annotations.svelte.js';
	import { BookSearch } from '#lib/reader/search.svelte.js';
	import { ReadingTimer } from '#lib/reader/timer.js';
	import { ProgressSync, decideStart, type OtherDevice } from '#lib/reader/progress.js';
	import { ReaderPrefs } from '#lib/reader/settings.svelte.js';
	import {
		FONT_SCALE,
		HIGHLIGHT_COLORS,
		THEMES,
		ZOOM,
		type EngineHost,
		type HighlightColor,
		type Position,
		type ReaderEngine,
		type SearchHit,
		type TextSelection,
		type Theme,
		type TocItem
	} from '#lib/reader/types.js';
	import { onDestroy, onMount, tick } from 'svelte';
	import ArrowLeft from '@lucide/svelte/icons/arrow-left';
	import SearchIcon from '@lucide/svelte/icons/search';
	import BookmarkIcon from '@lucide/svelte/icons/bookmark';
	import LocateFixed from '@lucide/svelte/icons/locate-fixed';
	import TableOfContents from '@lucide/svelte/icons/table-of-contents';
	import TypeIcon from '@lucide/svelte/icons/type';
	import Maximize from '@lucide/svelte/icons/maximize';
	import Minimize from '@lucide/svelte/icons/minimize';
	import XIcon from '@lucide/svelte/icons/x';
	import BookX from '@lucide/svelte/icons/book-x';
	import BookCover from '#lib/components/BookCover.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import ChevronLeft from '@lucide/svelte/icons/chevron-left';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';

	type Book = components['schemas']['Book'];
	let { book, userId }: { book: Book; userId: string } = $props();

	const prefs = new ReaderPrefs();
	// The page keys this component by book id, so `book` never changes during its life.
	// svelte-ignore state_referenced_locally
	const sync = new ProgressSync(userId, book.id);
	// svelte-ignore state_referenced_locally
	const marks = new Annotations(book.id);
	const search = new BookSearch();
	// svelte-ignore state_referenced_locally
	const timer = new ReadingTimer(book.id);

	let root: HTMLDivElement;
	let stage: HTMLDivElement;
	let engine = $state.raw<ReaderEngine | null>(null);

	let status = $state<'loading' | 'ready' | 'error'>('loading');
	let errorText = $state('');
	let toc = $state<TocItem[]>([]);
	let pos = $state<Position>({ locator: '', percent: 0, label: '' });
	let sheet = $state<null | 'toc' | 'marks' | 'search' | 'settings' | 'goto'>(null);
	let selection = $state.raw<TextSelection | null>(null);
	// Set while the reader is looking at a bookmark or search result: where they were before they
	// jumped. Their place is not saved until they either go back or choose to read from here.
	let peek = $state.raw<Position | null>(null);
	let chrome = $state(true);
	let fullscreen = $state(false);
	let canFullscreen = $state(false);
	let otherDevice = $state<OtherDevice | null>(null);
	let signedOut = $state(false);
	// The first position an engine reports is just where we restored to, not something the reader
	// did: showing it is right, saving it would make an idle device overwrite a further one.
	let baseline: string | null = null;
	let scrubbing = $state(false);
	let scrubValue = $state(0);
	let gotoValue = $state('');

	const isPdf = $derived(book.format === 'pdf');
	const shownPercent = $derived(scrubbing ? scrubValue : pos.percent);

	const host: EngineHost = {
		position(p) {
			pos = p;
			// Page turns and scrolling inside the book's frame don't reach the window.
			timer.active();
			if (baseline === null) {
				baseline = p.locator;
				return;
			}
			if (peek) return;
			if (p.locator !== baseline) baseline = ''; // the reader has moved: everything saves now
			if (baseline === '') sync.record(p);
		},
		selection(sel) {
			selection = sel;
		},
		tap(zone) {
			if (zone === 'prev') engine?.prev();
			else if (zone === 'next') engine?.next();
			else chrome = !chrome;
		},
		key: (e) => onKey(e),
		zoomChanged(z) {
			prefs.setZoom(z);
		},
		contents(items) {
			toc = items;
		}
	};

	onMount(() => {
		canFullscreen = !!document.fullscreenEnabled;
		void start();
		const hide = () => {
			if (document.visibilityState === 'hidden') void sync.flush(true);
		};
		document.addEventListener('visibilitychange', hide);
		window.addEventListener('pagehide', hide);
		return () => {
			document.removeEventListener('visibilitychange', hide);
			window.removeEventListener('pagehide', hide);
		};
	});

	onDestroy(() => {
		sync.destroy();
		timer.stop();
		search.cancel();
		engine?.destroy();
		engine = null;
	});

	$effect(() => {
		engine?.setHighlights(
			marks.highlights.map((h) => ({ locator: h.locator, color: h.color ?? 'yellow' }))
		);
	});

	// The bookmark on the page being shown, if there is one. Reading `pos` makes it re-check
	// after every page turn.
	const bookmarkHere = $derived.by(() => {
		const e = engine;
		if (!e || !pos.locator) return null;
		return marks.bookmarks.find((b) => e.isHere(b.locator)) ?? null;
	});

	let bookmarkBusy = false;
	async function toggleBookmark() {
		if (bookmarkBusy || status !== 'ready' || !pos.locator) return;
		bookmarkBusy = true;
		try {
			const here = bookmarkHere;
			if (!here) await marks.addBookmark(pos);
			else if (
				!here.note ||
				(await dialogs.ask({ title: 'Remove this bookmark and its note?', body: 'The note can’t be recovered.', confirm: 'Remove', danger: true }))
			)
				await marks.remove(here.id);
		} finally {
			bookmarkBusy = false;
		}
	}

	async function highlight(color: HighlightColor, withNote = false) {
		const sel = selection;
		if (!sel) return;
		selection = null;
		engine?.clearSelection();
		const made = await marks.addHighlight(sel, color);
		if (made && withNote) sheet = 'marks';
	}

	/** Go and look at another place without giving up the saved reading position. */
	async function jump(locator: string) {
		if (!engine) return;
		if (!peek) peek = { ...pos };
		sheet = null;
		await engine.goToLocator(locator);
	}

	async function jumpToHit(hit: SearchHit) {
		await jump(hit.locator);
		engine?.flash(hit);
	}

	async function backFromPeek() {
		if (!peek || !engine) return;
		const origin = peek;
		await engine.goToLocator(origin.locator);
		peek = null;
	}

	function readFromHere() {
		peek = null;
		baseline = '';
		sync.record(pos);
	}

	// Push preference changes to the engine and remember them on this device.
	$effect(() => {
		const s = prefs.snapshot();
		engine?.apply(s);
		prefs.save();
	});

	async function start() {
		sync.onConflict = (other) => (otherDevice = other);
		sync.onSignedOut = (out) => (signedOut = out);
		void marks.load();
		try {
			const remote = await sync.remote();
			const decision = decideStart(sync.local(), remote);
			otherDevice = decision.otherDevice;
			if (otherDevice) sync.hold();
			const s = prefs.snapshot();
			await tick();

			if (book.format === 'pdf') {
				const { PdfEngine } = await import('#lib/reader/pdf.js');
				engine = new PdfEngine(stage, `/api/books/${book.id}/file`, host, s);
			} else {
				const res = await fetch(`/api/books/${book.id}/file`);
				if (!res.ok) throw new Error(`file ${res.status}`);
				const data = await res.arrayBuffer();
				const { EpubEngine } = await import('#lib/reader/epub.js');
				engine = new EpubEngine(stage, data, book.id, host, s);
			}
			await engine.open(decision.start);
			status = 'ready';
			if (engine) timer.start();
		} catch (e) {
			console.error('Could not open book', e);
			errorText = explain(e);
			status = 'error';
		}
	}

	function explain(e: unknown): string {
		const name = (e as { name?: string })?.name;
		if (name === 'PasswordException') return 'This PDF is password-protected and can’t be opened here.';
		if (name === 'InvalidPDFException' || name === 'FormatError')
			return 'This PDF looks damaged and couldn’t be read.';
		if (String((e as Error)?.message).startsWith('file '))
			return 'The file couldn’t be loaded. Check your connection and try again.';
		return 'This book couldn’t be opened. The file may be damaged.';
	}

	function acceptOtherDevice() {
		if (otherDevice) {
			sync.adopt(otherDevice);
			peek = null;
			void engine?.goToLocator(otherDevice.locator);
		}
		otherDevice = null;
	}

	function stayHere() {
		if (otherDevice) sync.overwrite(otherDevice);
		otherDevice = null;
	}

	// ---- keyboard ---------------------------------------------------------------------

	function onKey(e: KeyboardEvent): boolean {
		if (e.ctrlKey || e.metaKey || e.altKey) return false;
		if (dialogs.current) return false; // a confirm dialog is up: keys belong to it
		const t = e.target as HTMLElement | null;
		if (t && ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName)) return false;
		if (!engine || status !== 'ready') return false;

		if (e.key === 'Escape') {
			if (sheet) {
				sheet = null;
				return true;
			}
			return false;
		}
		if (sheet) {
			// A sheet is open: only the toggles below apply, not page turns.
			if (!['t', 's', 'g', 'm', '/'].includes(e.key.toLowerCase())) return false;
		}
		switch (e.key) {
			case 'ArrowRight':
				engine.next();
				return true;
			case 'ArrowLeft':
				engine.prev();
				return true;
			case 'PageDown':
			case ' ':
				if (isPdf) return false; // native scrolling is right for a continuous page
				if (e.key === ' ' && e.shiftKey) engine.prev();
				else engine.next();
				return true;
			case 'PageUp':
				if (isPdf) return false;
				engine.prev();
				return true;
			case 'Home':
				if (isPdf) return false;
				engine.goToPercent(0);
				return true;
			case 'End':
				if (isPdf) return false;
				engine.goToPercent(100);
				return true;
			case '+':
			case '=':
				bigger();
				return true;
			case '-':
				smaller();
				return true;
		}
		switch (e.key.toLowerCase()) {
			case 't':
				toggle('toc');
				return true;
			case 'm':
				toggle('marks');
				return true;
			case '/':
				toggle('search');
				return true;
			case 'b':
				void toggleBookmark();
				return true;
			case 's':
				toggle('settings');
				return true;
			case 'g':
				toggle('goto');
				return true;
			case 'f':
				void toggleFullscreen();
				return true;
			case 'h':
				chrome = !chrome;
				return true;
		}
		return false;
	}

	function onWindowKey(e: KeyboardEvent) {
		if (onKey(e)) e.preventDefault();
	}

	// ---- actions ----------------------------------------------------------------------

	function toggle(name: 'toc' | 'marks' | 'search' | 'settings' | 'goto') {
		sheet = sheet === name ? null : name;
		if (sheet === 'goto') gotoValue = isPdf ? String(pageNow()) : String(Math.round(pos.percent));
	}

	const pageNow = () => Number(/Page (\d+)/.exec(pos.label)?.[1] ?? 1);

	function bigger() {
		if (isPdf) prefs.setZoom(prefs.zoom * 1.15);
		else prefs.setFontScale(prefs.fontScale + FONT_SCALE.step);
	}
	function smaller() {
		if (isPdf) prefs.setZoom(prefs.zoom / 1.15);
		else prefs.setFontScale(prefs.fontScale - FONT_SCALE.step);
	}

	function openToc(item: TocItem) {
		engine?.goTo(item.id);
		sheet = null;
	}

	function submitGoto(e: SubmitEvent) {
		e.preventDefault();
		const n = Number(gotoValue);
		if (!Number.isFinite(n)) return;
		if (isPdf) (engine as unknown as { goToPage(n: number): void }).goToPage(n);
		else engine?.goToPercent(n);
		sheet = null;
	}

	async function toggleFullscreen() {
		try {
			if (document.fullscreenElement) await document.exitFullscreen();
			else await root.requestFullscreen();
		} catch {
			/* refused by the browser: stay as we are */
		}
	}

	function exit(e: MouseEvent) {
		void sync.flush(true);
		// Normal in-app navigation; keepalive above covers the case where it is slow.
		void e;
	}
</script>

<svelte:window onkeydown={onWindowKey} />
<svelte:document onfullscreenchange={() => (fullscreen = !!document.fullscreenElement)} />

<div class="reader" data-theme={prefs.theme} bind:this={root} style:--bg={THEMES[prefs.theme].bg} style:--fg={THEMES[prefs.theme].fg}>
	<header class="bar top" class:hidden={!chrome}>
		<a class="icon back" href="/library" onclick={exit} aria-label="Back to library"><ArrowLeft size={20} /></a>
		<h1 class="title" title={book.title}>{book.title}</h1>
		<div class="tools">
			<button class="icon" onclick={() => toggle('search')} disabled={status !== 'ready'} aria-label="Search" aria-keyshortcuts="/" aria-expanded={sheet === 'search'} use:tip={{ text: 'Search in book', keys: '/' }}><SearchIcon size={19} /></button>
			<button class="icon" class:on={bookmarkHere} onclick={toggleBookmark} disabled={status !== 'ready'} aria-label="Bookmark this page" aria-pressed={!!bookmarkHere} aria-keyshortcuts="b" use:tip={{ text: 'Bookmark this page', keys: 'B' }}><BookmarkIcon size={19} fill={bookmarkHere ? 'currentColor' : 'none'} /></button>
			<button class="icon" onclick={() => toggle('goto')} aria-label="Go to…" aria-keyshortcuts="g" use:tip={{ text: 'Go to', keys: 'G' }}><LocateFixed size={19} /></button>
			<button class="icon" onclick={() => toggle('toc')} aria-label="Contents" aria-keyshortcuts="t" aria-expanded={sheet === 'toc' || sheet === 'marks'} use:tip={{ text: 'Contents', keys: 'T' }}><TableOfContents size={19} /></button>
			<button class="icon" onclick={() => toggle('settings')} aria-label="Display settings" aria-keyshortcuts="s" aria-expanded={sheet === 'settings'} use:tip={{ text: 'Display settings', keys: 'S' }}><TypeIcon size={19} /></button>
			{#if canFullscreen}
				<button class="icon" onclick={toggleFullscreen} aria-label={fullscreen ? 'Exit full screen' : 'Full screen'} aria-keyshortcuts="f" use:tip={{ text: 'Full screen', keys: 'F' }}>{#if fullscreen}<Minimize size={18} />{:else}<Maximize size={18} />{/if}</button>
			{/if}
		</div>
	</header>

	<div class="stage" class:epub={!isPdf} bind:this={stage} data-testid="stage"></div>

	{#if status === 'loading'}
		<!-- The book's own cover while it opens. Shown after a moment, so a quick open doesn't flash. -->
		<div class="overlay opening" aria-live="polite">
			<div class="opening-cover" aria-hidden="true">
				<BookCover id={book.id} title={book.title} author={book.author} hasCover={book.has_cover} format={book.format} type={book.document_type} eager />
			</div>
			<span class="loading-bar" aria-hidden="true"></span>
			<span class="opening-text">Opening…</span>
		</div>
	{:else if status === 'error'}
		<div class="overlay">
			<EmptyState icon={BookX} title="Couldn’t open this book" tone="error">
				{errorText}
				{#snippet actions()}
					{#if book.downloads_allowed}
						<a class="btn secondary" href="/api/books/{book.id}/file" data-sveltekit-reload>Open the original file</a>
					{/if}
					<a class="btn secondary" href="/library">Back to library</a>
				{/snippet}
			</EmptyState>
		</div>
	{/if}

	{#if !isPdf && status === 'ready'}
		<button class="edge prev" onclick={() => engine?.prev()} aria-label="Previous page" tabindex="-1"><ChevronLeft size={30} strokeWidth={1.5} /></button>
		<button class="edge next" onclick={() => engine?.next()} aria-label="Next page" tabindex="-1"><ChevronRight size={30} strokeWidth={1.5} /></button>
	{/if}

	{#if signedOut}
		<div class="banner" role="alert">
			<span>You’ve been signed out. Your place is kept on this device only.</span>
			<a class="btn small" href="/login" data-sveltekit-reload>Sign in</a>
		</div>
	{:else if marks.error}
		<div class="banner" role="alert">
			<span>{marks.error}</span>
			<button class="btn secondary small" onclick={() => (marks.error = '')}>Dismiss</button>
		</div>
	{:else if selection && !otherDevice}
		<div class="banner" role="toolbar" aria-label="Highlight selected text">
			{#each Object.entries(HIGHLIGHT_COLORS) as [name, hex] (name)}
				<button class="swatch" style:background={hex} onclick={() => highlight(name as HighlightColor)} aria-label="Highlight {name}"></button>
			{/each}
			<button class="btn secondary small" onclick={() => highlight('yellow', true)}>Highlight and add note</button>
		</div>
	{:else if peek && !otherDevice}
		<div class="banner" role="status" data-testid="peek">
			<span>Your place is kept while you look around.</span>
			<button class="btn small" onclick={backFromPeek}>Back to {peek.label || `${Math.round(peek.percent)}%`}</button>
			<button class="btn secondary small" onclick={readFromHere}>Read from here</button>
		</div>
	{/if}

	{#if otherDevice && !signedOut}
		<div class="banner" role="status">
			<span>You read further on another device ({Math.round(otherDevice.percent)}%).</span>
			<button class="btn small" onclick={acceptOtherDevice}>Continue from there</button>
			<button class="btn secondary small" onclick={stayHere}>Stay here</button>
		</div>
	{/if}

	<footer class="bar bottom" class:hidden={!chrome}>
		<span class="where" data-testid="where" data-locator={pos.locator} aria-live="off">{pos.label || ' '}</span>
		<input
			class="slider"
			type="range"
			min="0"
			max="100"
			step="0.1"
			value={shownPercent}
			disabled={status !== 'ready'}
			aria-label="Reading position"
			aria-valuetext="{Math.round(shownPercent)} percent"
			oninput={(e) => {
				scrubbing = true;
				scrubValue = Number(e.currentTarget.value);
			}}
			onchange={(e) => {
				engine?.goToPercent(Number(e.currentTarget.value));
				scrubbing = false;
			}}
		/>
		<span class="pct" data-testid="percent">{Math.round(shownPercent)}%</span>
	</footer>

	{#if sheet}
		<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
		<div class="scrim" onclick={() => (sheet = null)}></div>
		<div class="sheet" role="dialog" aria-modal="true" aria-label={{ toc: 'Contents', marks: 'Bookmarks and highlights', search: 'Search', goto: 'Go to', settings: 'Display settings' }[sheet]}>
			<button class="close icon" onclick={() => (sheet = null)} aria-label="Close"><XIcon size={19} /></button>

			{#if sheet === 'toc' || sheet === 'marks'}
				<div class="tabs segmented" role="tablist">
					<button role="tab" aria-selected={sheet === 'toc'} onclick={() => (sheet = 'toc')}>Contents</button>
					<button role="tab" aria-selected={sheet === 'marks'} onclick={() => (sheet = 'marks')}>Bookmarks</button>
				</div>
			{/if}

			{#if sheet === 'search'}
				<SearchPanel {search} {engine} scanned={book.has_text_layer === false} onjump={jumpToHit} onclose={() => (sheet = null)} />
			{:else if sheet === 'marks'}
				<MarksList {marks} onjump={jump} />
			{:else if sheet === 'toc'}
				{#if toc.length === 0}
					<p class="muted">This book has no table of contents.</p>
				{:else}
					<ul class="toc">
						{#each toc as item (item.id)}
							<li style:padding-left="{item.depth * 1}rem">
								<button class="toc-item" onclick={() => openToc(item)}>{item.label}</button>
							</li>
						{/each}
					</ul>
				{/if}
			{:else if sheet === 'goto'}
				<h2>Go to</h2>
				<form class="goto" onsubmit={submitGoto}>
					<label>
						{isPdf ? `Page (1–${(engine as unknown as { pageCount: number })?.pageCount ?? ''})` : 'Percent through the book'}
						<!-- svelte-ignore a11y_autofocus -->
						<input type="number" bind:value={gotoValue} min={isPdf ? 1 : 0} max={isPdf ? undefined : 100} step="1" inputmode="numeric" autofocus />
					</label>
					<button class="btn">Go</button>
				</form>
			{:else}
				<h2>Display</h2>
				<div class="group" role="radiogroup" aria-label="Theme">
					{#each Object.entries(THEMES) as [name, t] (name)}
						<button
							class="theme"
							role="radio"
							aria-checked={prefs.theme === name}
							style:--sw-bg={t.bg}
							style:--sw-fg={t.fg}
							onclick={() => (prefs.theme = name as Theme)}>{t.label}</button
						>
					{/each}
				</div>

				{#if isPdf}
					<div class="group row">
						<span>Zoom</span>
						<button class="btn secondary" onclick={smaller} aria-label="Zoom out" disabled={prefs.zoom <= ZOOM.min}>−</button>
						<output>{Math.round(prefs.zoom * 100)}%</output>
						<button class="btn secondary" onclick={bigger} aria-label="Zoom in" disabled={prefs.zoom >= ZOOM.max}>+</button>
						<button class="btn secondary" onclick={() => prefs.setZoom(1)}>Fit width</button>
					</div>
				{:else}
					<div class="group row">
						<span>Text size</span>
						<button class="btn secondary" onclick={smaller} aria-label="Smaller text" disabled={prefs.fontScale <= FONT_SCALE.min}>A−</button>
						<output>{prefs.fontScale}%</output>
						<button class="btn secondary" onclick={bigger} aria-label="Larger text" disabled={prefs.fontScale >= FONT_SCALE.max}>A+</button>
						<button class="btn secondary" onclick={() => prefs.setFontScale(FONT_SCALE.default)}>Reset</button>
					</div>
				{/if}

				<details class="keys">
					<summary>Keyboard shortcuts</summary>
					<dl>
						<dt>← →</dt><dd>Previous / next {isPdf ? 'page' : 'page'}</dd>
						{#if !isPdf}<dt>Space, Page Up/Down</dt><dd>Scroll by page</dd>{/if}
						<dt>t</dt><dd>Contents</dd>
						<dt>/</dt><dd>Search this book</dd>
						<dt>b</dt><dd>Bookmark this page</dd>
						<dt>m</dt><dd>Bookmarks and highlights</dd>
						<dt>g</dt><dd>Go to {isPdf ? 'page' : 'percent'}</dd>
						<dt>s</dt><dd>Display settings</dd>
						<dt>+ / −</dt><dd>{isPdf ? 'Zoom' : 'Text size'}</dd>
						<dt>f</dt><dd>Full screen</dd>
						<dt>h</dt><dd>Hide / show toolbars</dd>
					</dl>
				</details>
			{/if}
		</div>
	{/if}
</div>

<style>
	.reader {
		--bar-h: 52px;
		--bar-bg: color-mix(in srgb, var(--bg) 88%, transparent);
		--line: color-mix(in srgb, var(--fg) 14%, transparent);
		/* The app's shared controls read these; inside the reader they follow the page theme. */
		--surface: var(--bg);
		--ink: var(--fg);
		--muted: color-mix(in srgb, var(--fg) 62%, var(--bg));
		--sunken: color-mix(in srgb, var(--fg) 6%, var(--bg));
		--border: var(--line);
		--border-strong: color-mix(in srgb, var(--fg) 22%, transparent);
		--accent: var(--green-600);
		--accent-hover: var(--green-700);
		--accent-ink: #ffffff;
		--accent-soft: color-mix(in srgb, var(--green-600) 14%, var(--bg));
		position: fixed;
		inset: 0;
		z-index: 20;
		background: var(--bg);
		color: var(--fg);
		display: block;
		font-family: var(--sans);
	}
	.reader[data-theme='dark'] {
		--accent: var(--green-300);
		--accent-hover: var(--green-200);
		--accent-ink: var(--green-950);
		--accent-soft: color-mix(in srgb, var(--green-300) 16%, var(--bg));
	}
	.reader[data-theme='sepia'] {
		--accent: #7a5a2e;
		--accent-hover: #634822;
		--accent-soft: color-mix(in srgb, #7a5a2e 14%, var(--bg));
	}
	.stage {
		position: absolute;
		inset: var(--bar-h) 0 var(--bar-h) 0;
	}
	.stage.epub {
		inset: var(--bar-h) max(0px, calc((100% - 52rem) / 2)) var(--bar-h);
		padding-inline: clamp(8px, 3vw, 24px);
	}
	.bar {
		position: absolute;
		left: 0;
		right: 0;
		height: var(--bar-h);
		display: flex;
		align-items: center;
		gap: var(--space-8);
		padding-inline: var(--space-8);
		background: var(--bar-bg);
		backdrop-filter: saturate(1.3) blur(12px);
		z-index: 3;
		transition:
			opacity 0.2s ease,
			translate 0.2s ease;
	}
	.bar.hidden {
		opacity: 0;
		pointer-events: none;
	}
	.top.hidden {
		translate: 0 -8px;
	}
	.bottom.hidden {
		translate: 0 8px;
	}
	.top {
		top: 0;
		border-bottom: 1px solid var(--line);
	}
	.bottom {
		bottom: 0;
		border-top: 1px solid var(--line);
		padding-bottom: env(safe-area-inset-bottom);
	}
	.title {
		flex: 1;
		min-width: 0;
		margin: 0;
		font-family: var(--serif);
		font-size: var(--text-16);
		font-weight: 600;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.tools {
		display: flex;
		gap: var(--space-2);
	}
	@media (max-width: 600px) {
		/* No room for a title next to the buttons; half a letter of it is worse than none. */
		.title {
			visibility: hidden;
		}
	}
	.icon {
		min-width: 44px;
		min-height: 44px;
		display: inline-grid;
		place-items: center;
		background: none;
		border: 0;
		border-radius: var(--radius);
		color: inherit;
		font: inherit;
		font-size: var(--text-18);
		opacity: 0.85;
		transition:
			background-color 0.15s,
			opacity 0.15s;
		text-decoration: none;
		cursor: pointer;
	}
	.icon:hover,
	.icon[aria-expanded='true'] {
		background: var(--line);
		opacity: 1;
	}
	.where {
		font-size: var(--text-13);
		min-width: 5.5rem;
		max-width: 28vw;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
		opacity: 0.8;
	}
	.pct {
		font-size: var(--text-13);
		width: 3ch;
		text-align: right;
		font-variant-numeric: tabular-nums;
	}
	.slider {
		flex: 1;
		min-width: 0;
		accent-color: var(--accent);
		height: 44px;
		cursor: pointer;
	}
	.overlay {
		position: absolute;
		inset: var(--bar-h) 0;
		display: grid;
		place-content: center;
		justify-items: center;
		text-align: center;
		gap: var(--space-8);
		padding: var(--space-16);
		z-index: 2;
		background: var(--bg);
	}
	.opening > * {
		animation: appear-late 0.3s ease-out 0.25s both;
	}
	.opening-cover {
		width: 7.5rem;
		margin-bottom: var(--space-12);
	}
	.opening-text {
		font-size: var(--text-13);
		color: var(--muted);
	}
	.edge {
		position: absolute;
		top: 50%;
		translate: 0 -50%;
		display: grid;
		place-items: center;
		width: 44px;
		height: 96px;
		border: 0;
		background: none;
		color: inherit;
		opacity: 0;
		cursor: pointer;
		z-index: 2;
	}
	.edge.prev {
		left: 0;
	}
	.edge.next {
		right: 0;
	}
	@media (hover: hover) {
		.edge:hover {
			opacity: 0.55;
		}
	}
	@media (hover: none) {
		.edge {
			display: none; /* touch uses tap zones and swipes */
		}
	}
	.banner {
		position: absolute;
		left: 50%;
		translate: -50% 0;
		bottom: calc(var(--bar-h) + 0.75rem);
		max-width: calc(100% - 1.5rem);
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-8) var(--space-12);
		padding: var(--space-10) var(--space-12) var(--space-10) var(--space-16);
		background: var(--fg);
		color: var(--bg);
		border-radius: var(--radius-lg);
		box-shadow: 0 10px 30px -6px rgb(0 0 0 / 0.4);
		animation: pop 0.18s ease-out;
		z-index: 4;
		font-size: var(--text-14);
	}
	.banner :global(.btn) {
		min-height: 36px;
		padding: var(--space-4) var(--space-12);
		/* The banner is inverted, so its buttons are too. */
		--surface: var(--fg);
		--ink: var(--bg);
		--sunken: color-mix(in srgb, var(--bg) 12%, var(--fg));
		--border-strong: color-mix(in srgb, var(--bg) 35%, transparent);
	}
	@keyframes pop {
		from {
			opacity: 0;
			translate: -50% 6px;
		}
	}
	.scrim {
		position: absolute;
		inset: 0;
		background: rgb(0 0 0 / 0.3);
		z-index: 5;
		animation: fade 0.18s ease-out;
	}
	@keyframes fade {
		from {
			opacity: 0;
		}
	}
	@keyframes slide-in {
		from {
			transform: translateX(24px);
			opacity: 0;
		}
	}
	@keyframes slide-up {
		from {
			transform: translateY(40px);
			opacity: 0;
		}
	}
	.sheet {
		position: absolute;
		z-index: 6;
		top: 0;
		right: 0;
		bottom: 0;
		width: min(24rem, 100%);
		overflow: auto;
		background: var(--bg);
		color: var(--fg);
		border-left: 1px solid var(--line);
		padding: var(--space-16) var(--space-16) var(--space-32);
		box-shadow: -10px 0 40px -10px rgb(0 0 0 / 0.3);
		animation: slide-in 0.22s cubic-bezier(0.2, 0.8, 0.2, 1);
	}
	@media (max-width: 600px) {
		/* On a phone the sheet rises from the bottom like a native one. */
		.sheet {
			top: auto;
			width: 100%;
			max-height: 75%;
			border-left: 0;
			border-top: 1px solid var(--line);
			border-radius: 18px 18px 0 0;
			padding-bottom: calc(var(--space-32) + env(safe-area-inset-bottom));
			animation-name: slide-up;
		}
	}
	.close {
		position: absolute;
		top: 0.4rem;
		right: 0.4rem;
	}
	.icon.on {
		color: var(--accent);
		opacity: 1;
	}
	.icon:disabled {
		opacity: 0.4;
		cursor: default;
	}
	.swatch {
		width: 36px;
		height: 36px;
		border-radius: 50%;
		border: 2px solid var(--bg);
		cursor: pointer;
	}
	.tabs {
		margin: 0 2.75rem var(--space-12) 0;
	}
	h2 {
		margin: var(--space-4) 0 var(--space-12);
		font-size: var(--text-18);
	}
	.toc {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.toc-item {
		display: block;
		width: 100%;
		text-align: left;
		background: none;
		border: 0;
		border-radius: var(--radius-sm);
		padding: var(--space-10) var(--space-8);
		min-height: 44px;
		color: inherit;
		font: inherit;
		cursor: pointer;
	}
	.toc-item:hover {
		background: var(--line);
	}
	.goto {
		display: grid;
		gap: var(--space-12);
	}
	.goto label {
		display: grid;
		gap: var(--space-6);
	}
	.group {
		display: flex;
		gap: var(--space-8);
		flex-wrap: wrap;
		margin-bottom: var(--space-16);
		align-items: center;
	}
	.group.row output {
		min-width: 4ch;
		text-align: center;
		font-variant-numeric: tabular-nums;
	}
	.theme {
		flex: 1;
		min-height: 48px;
		border: 1px solid color-mix(in srgb, var(--fg) 20%, transparent);
		border-radius: var(--radius-lg);
		background: var(--sw-bg);
		color: var(--sw-fg);
		font: inherit;
		cursor: pointer;
	}
	.theme[aria-checked='true'] {
		border-color: var(--accent);
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}
	.keys {
		margin-top: var(--space-16);
		font-size: var(--text-14);
	}
	.keys dl {
		display: grid;
		grid-template-columns: auto 1fr;
		gap: var(--space-6) var(--space-16);
		margin: var(--space-10) 0 0;
	}
	.keys dt {
		font-family: monospace;
		opacity: 0.85;
	}
	.keys dd {
		margin: 0;
	}
	.reader :global(.btn) {
		color: inherit;
	}
	button:focus-visible,
	a:focus-visible,
	input:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}
</style>
