import ePub, { EpubCFI } from 'epubjs';
import { excerpt, findMatches } from './match.js';
import { Shield, framesCallListeners } from './shield.js';
import {
	HIGHLIGHT_COLORS,
	THEMES,
	type EngineHost,
	type HighlightColor,
	type ReaderEngine,
	type ReaderSettings,
	type SearchHit,
	type TocItem
} from './types.js';

/* eslint-disable @typescript-eslint/no-explicit-any -- epubjs's typings are partial */

const SWIPE_MIN_PX = 50;
const TAP_MAX_MS = 450;
const TAP_MAX_MOVE_PX = 10;
const FLASH_MS = 4000;

/**
 * EPUB content is untrusted HTML. epub.js renders it in an iframe; with
 * `allowScriptedContent: false` that iframe is sandboxed, so scripts inside a book never run.
 * Safari then doesn't call our listeners inside it either; `Shield` stands in for them there.
 */
export class EpubEngine implements ReaderEngine {
	readonly kind = 'epub' as const;
	private book: any;
	private rendition: any;
	private locationsReady = false;
	private current: any = null;
	private tocHrefs = new Map<string, string>();
	private destroyed = false;
	private settings: ReaderSettings;
	private highlights = new Map<string, HighlightColor>();
	private wanted: { locator: string; color: HighlightColor }[] = [];
	private selectedIn: any = null;
	private shield: Shield | null = null;
	private flashed: { cfi: string; timer: ReturnType<typeof setTimeout> } | null = null;

	constructor(
		private el: HTMLElement,
		data: ArrayBuffer,
		private bookId: string,
		private host: EngineHost,
		settings: ReaderSettings
	) {
		this.settings = { ...settings };
		this.book = (ePub as any)(data);
	}

	async open(initial: string | null): Promise<void> {
		await this.book.ready;
		this.rendition = this.book.renderTo(this.el, {
			width: '100%',
			height: '100%',
			flow: 'paginated',
			spread: 'none',
			allowScriptedContent: false
		});
		this.registerThemes();
		this.applyNow();
		if (framesCallListeners()) {
			this.rendition.hooks.content.register((contents: any) => this.wire(contents));
		} else {
			this.shield = new Shield(this.el, {
				frames: () =>
					this.rendition
						.getContents()
						.map((contents: any) => ({ contents, frame: contents.window.frameElement })),
				touch: (from, to, ms) => this.touched(from, to, ms),
				hasSelection: () => !!this.selectedIn,
				clearSelection: () => {
					this.clearSelection();
					this.host.selection(null);
				}
			});
		}
		this.rendition.on('relocated', (loc: any) => this.relocated(loc));
		this.rendition.on('selected', (cfi: string, contents: any) => this.selected(cfi, contents));
		this.drawHighlights();

		try {
			await this.rendition.display(initial || undefined);
		} catch {
			await this.rendition.display(); // a stale or foreign locator: start from the beginning
		}

		const nav = await this.book.loaded.navigation;
		const toc: TocItem[] = [];
		const walk = (items: any[], depth: number) => {
			for (const it of items ?? []) {
				const id = String(toc.length);
				this.tocHrefs.set(id, it.href);
				toc.push({ id, label: String(it.label ?? '').trim() || 'Untitled', depth });
				walk(it.subItems ?? it.subitems, depth + 1);
			}
		};
		walk(nav.toc, 0);

		void this.prepareLocations();
		this.host.contents(toc);
	}

	/** Page-number-like percentages need a pass over the whole book; cache it per book. */
	private async prepareLocations() {
		const key = `fbooks.loc.${this.bookId}`;
		try {
			const cached = localStorage.getItem(key);
			if (cached) {
				this.book.locations.load(cached);
				this.locationsReady = true;
			}
		} catch {
			/* ignore */
		}
		if (!this.locationsReady) {
			await this.book.locations.generate(1024);
			if (this.destroyed) return;
			this.locationsReady = true;
			try {
				localStorage.setItem(key, this.book.locations.save());
			} catch {
				/* too big for storage: regenerate next time */
			}
		}
		if (this.current) this.relocated(this.current);
	}

	private selected(cfi: string, contents: any) {
		if (this.destroyed || !this.current) return;
		const quote = String(contents.window.getSelection()?.toString() ?? '')
			.replace(/\s+/g, ' ')
			.trim();
		if (!quote) return;
		this.selectedIn = contents;
		let percent = 0;
		if (this.locationsReady) percent = (this.book.locations.percentageFromCfi(cfi) ?? 0) * 100;
		this.host.selection({
			locator: cfi,
			quote,
			percent: Math.min(100, Math.max(0, percent)),
			label: this.labelFor(this.current.start.href)
		});
	}

	private labelFor(href: string): string {
		try {
			return String(this.book.navigation.get(href)?.label ?? '').trim();
		} catch {
			return ''; // section without a TOC entry
		}
	}

	clearSelection() {
		try {
			this.selectedIn?.window?.getSelection()?.removeAllRanges();
		} catch {
			/* that chapter is no longer on screen */
		}
		this.selectedIn = null;
	}

	setHighlights(list: { locator: string; color: HighlightColor }[]) {
		this.wanted = list;
		this.drawHighlights();
	}

	private drawHighlights() {
		if (!this.rendition || this.destroyed) return;
		const next = new Map(this.wanted.map((h) => [h.locator, h.color]));
		for (const [cfi, color] of this.highlights) {
			if (next.get(cfi) !== color) {
				this.rendition.annotations.remove(cfi, 'highlight');
				this.highlights.delete(cfi);
			}
		}
		for (const [cfi, color] of next) {
			if (this.highlights.has(cfi)) continue;
			try {
				this.rendition.annotations.highlight(cfi, {}, undefined, 'fb-highlight', {
					fill: HIGHLIGHT_COLORS[color],
					'fill-opacity': '0.35',
					'mix-blend-mode': 'normal'
				});
				this.highlights.set(cfi, color);
			} catch {
				/* a locator this copy of the book doesn't understand: it stays in the list only */
			}
		}
	}

	/**
	 * epub.js has a search of its own, but it reports one match per text node and misses some near
	 * the end of a chapter, so this walks each chapter's text itself.
	 */
	async *search(query: string, signal: AbortSignal): AsyncGenerator<SearchHit[]> {
		const sections: any[] = [];
		this.book.spine.each((s: any) => sections.push(s));
		for (const section of sections) {
			if (signal.aborted || this.destroyed) return;
			let doc: Document;
			try {
				// A separate copy, so searching never touches the chapter that is on screen.
				doc = await this.book.load(section.url);
			} catch {
				continue; // one unreadable chapter shouldn't end the search
			}
			if (signal.aborted || this.destroyed) return;
			const root = doc.querySelector('body') ?? doc.documentElement;
			const walker = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT);
			const nodes: { node: Text; start: number }[] = [];
			let text = '';
			while (walker.nextNode()) {
				const node = walker.currentNode as Text;
				if (node.parentElement?.closest('script, style')) continue;
				nodes.push({ node, start: text.length });
				text += node.data;
			}
			let n = 0;
			const at = (offset: number) => {
				if (nodes[n].start > offset) n = 0;
				while (n + 1 < nodes.length && nodes[n + 1].start <= offset) n++;
				return nodes[n];
			};
			const hits: SearchHit[] = [];
			const label = this.labelFor(section.href);
			for (const m of findMatches(text, query)) {
				const range = doc.createRange();
				const a = at(m.start);
				range.setStart(a.node, m.start - a.start);
				const b = at(m.end - 1);
				range.setEnd(b.node, m.end - b.start);
				hits.push({
					locator: section.cfiFromRange(range),
					label,
					...excerpt(text, m.start, m.end)
				});
			}
			yield hits;
			await new Promise((r) => setTimeout(r, 0));
		}
	}

	flash(hit: SearchHit) {
		this.unflash();
		try {
			this.rendition.annotations.underline(hit.locator, {}, undefined, 'fb-search-hit', {
				stroke: '#e11d48',
				'stroke-opacity': '0.9',
				'stroke-width': '2'
			});
		} catch {
			return;
		}
		this.flashed = { cfi: hit.locator, timer: setTimeout(() => this.unflash(), FLASH_MS) };
	}

	private unflash() {
		if (!this.flashed) return;
		clearTimeout(this.flashed.timer);
		if (!this.destroyed) this.rendition.annotations.remove(this.flashed.cfi, 'underline');
		this.flashed = null;
	}

	isHere(locator: string): boolean {
		const loc = this.current;
		if (!loc?.start?.cfi || !loc?.end?.cfi) return false;
		if (locator === loc.start.cfi) return true;
		try {
			const cmp = new (EpubCFI as any)();
			return cmp.compare(locator, loc.start.cfi) >= 0 && cmp.compare(locator, loc.end.cfi) < 0;
		} catch {
			return false;
		}
	}

	private relocated(loc: any) {
		if (this.destroyed || !loc?.start) return;
		if (loc.start.cfi !== this.current?.start?.cfi) {
			this.host.selection(null);
			if (this.shield) this.clearSelection();
		}
		this.current = loc;
		let percent: number;
		if (loc.atEnd) percent = 100;
		else if (this.locationsReady) {
			percent = (this.book.locations.percentageFromCfi(loc.start.cfi) ?? 0) * 100;
		} else {
			// Until the book is indexed: chapter number plus how far through this chapter's pages.
			const total = this.book.spine.length || 1;
			const d = loc.start.displayed;
			const within = d?.total ? (d.page - 1) / d.total : 0;
			percent = ((loc.start.index + within) / total) * 100;
		}
		const label = this.labelFor(loc.start.href);
		this.host.position({ locator: loc.start.cfi, percent: Math.min(100, percent), label });
	}

	/** Input inside the book's iframe never reaches our page, so forward it. */
	private wire(contents: any) {
		const doc: Document = contents.document;
		doc.addEventListener('keydown', (e) => {
			if (this.host.key(e)) e.preventDefault();
		});
		doc.addEventListener('selectionchange', () => {
			if (contents.window.getSelection()?.isCollapsed) this.host.selection(null);
		});

		let start: { x: number; y: number; t: number } | null = null;
		doc.addEventListener(
			'touchstart',
			(e) => {
				start =
					e.touches.length === 1
						? { x: e.touches[0].clientX, y: e.touches[0].clientY, t: Date.now() }
						: null;
			},
			{ passive: true }
		);
		doc.addEventListener('touchend', (e) => {
			if (!start || e.changedTouches.length !== 1) return;
			const s = start;
			start = null;
			// Dragging a selection handle sideways is not a page turn.
			if (contents.window.getSelection()?.toString()) return;
			// The book's iframe is as wide as all of the chapter's columns and is scrolled sideways
			// inside the stage, so a position inside it must be mapped to the window.
			const frame = contents.window.frameElement as HTMLElement | null;
			const { left, top } = frame?.getBoundingClientRect() ?? { left: 0, top: 0 };
			const to = e.changedTouches[0];
			this.touched(
				{ x: left + s.x, y: top + s.y },
				{ x: left + to.clientX, y: top + to.clientY },
				Date.now() - s.t,
				!!(e.target as Element | null)?.closest?.('a') // let links work
			);
		});
	}

	/** A finished touch, in window coordinates: a swipe or a tap on one side turns the page. */
	private touched(
		from: { x: number; y: number },
		to: { x: number; y: number },
		ms: number,
		onLink = false
	) {
		const dx = to.x - from.x;
		const dy = to.y - from.y;
		if (Math.abs(dx) >= SWIPE_MIN_PX && Math.abs(dx) > Math.abs(dy) * 1.5) {
			this.host.tap(dx < 0 ? 'next' : 'prev');
			return;
		}
		if (onLink || ms >= TAP_MAX_MS || Math.hypot(dx, dy) > TAP_MAX_MOVE_PX) return;
		const stage = this.el.getBoundingClientRect();
		const x = (from.x - stage.left) / (stage.width || 1);
		this.host.tap(x < 0.3 ? 'prev' : x > 0.7 ? 'next' : 'center');
	}

	private registerThemes() {
		for (const [name, t] of Object.entries(THEMES)) {
			this.rendition.themes.register(name, {
				body: { background: `${t.bg} !important`, color: `${t.fg} !important` },
				'body *': { color: 'inherit !important', 'background-color': 'transparent !important' },
				a: { color: 'inherit !important', 'text-decoration': 'underline' },
				// Math is often shipped as transparent images: keep them legible on dark pages.
				'body img': name === 'dark' ? { 'background-color': '#fff !important' } : {}
			});
		}
	}

	private applyNow() {
		this.rendition.themes.select(this.settings.theme);
		this.rendition.themes.fontSize(`${this.settings.fontScale}%`);
	}

	apply(next: ReaderSettings) {
		const sizeChanged = next.fontScale !== this.settings.fontScale;
		this.settings = { ...next };
		if (!this.rendition) return;
		this.applyNow();
		// Resizing text reflows the pages; keep the reader on the same spot.
		const cfi = this.current?.start?.cfi;
		if (sizeChanged && cfi) void this.rendition.display(cfi);
	}

	async goToLocator(locator: string) {
		await this.rendition.display(locator).catch(() => {});
	}

	goTo(tocId: string) {
		const href = this.tocHrefs.get(tocId);
		if (href) void this.rendition.display(href).catch(() => {});
	}

	next() {
		void this.rendition.next();
	}

	prev() {
		void this.rendition.prev();
	}

	goToPercent(percent: number) {
		const p = Math.min(100, Math.max(0, percent)) / 100;
		if (this.locationsReady) {
			const cfi = this.book.locations.cfiFromPercentage(p);
			if (cfi) void this.rendition.display(cfi).catch(() => {});
			return;
		}
		const idx = Math.min(this.book.spine.length - 1, Math.floor(p * this.book.spine.length));
		const item = this.book.spine.get(idx);
		if (item) void this.rendition.display(item.href).catch(() => {});
	}

	destroy() {
		this.destroyed = true;
		if (this.flashed) clearTimeout(this.flashed.timer);
		this.shield?.destroy();
		try {
			this.rendition?.destroy();
			this.book?.destroy();
		} catch {
			/* already torn down */
		}
	}
}
