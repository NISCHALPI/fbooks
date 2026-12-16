import ePub from 'epubjs';
import {
	THEMES,
	type EngineHost,
	type ReaderEngine,
	type ReaderSettings,
	type TocItem
} from './types.js';

/* eslint-disable @typescript-eslint/no-explicit-any -- epubjs's typings are partial */

const SWIPE_MIN_PX = 50;
const TAP_MAX_MS = 450;
const TAP_MAX_MOVE_PX = 10;

/**
 * EPUB content is untrusted HTML. epub.js renders it in an iframe; with
 * `allowScriptedContent: false` that iframe is sandboxed, so scripts inside a book never run.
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

	async open(initial: string | null): Promise<TocItem[]> {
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
		this.rendition.hooks.content.register((contents: any) => this.wire(contents));
		this.rendition.on('relocated', (loc: any) => this.relocated(loc));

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
		return toc;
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

	private relocated(loc: any) {
		if (this.destroyed || !loc?.start) return;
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
		let label = '';
		try {
			label = String(this.book.navigation.get(loc.start.href)?.label ?? '').trim();
		} catch {
			/* section without a TOC entry */
		}
		this.host.position({ locator: loc.start.cfi, percent: Math.min(100, percent), label });
	}

	/** Input inside the book's iframe never reaches our page, so forward it. */
	private wire(contents: any) {
		const doc: Document = contents.document;
		doc.addEventListener('keydown', (e) => {
			if (this.host.key(e)) e.preventDefault();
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
			const dx = e.changedTouches[0].clientX - start.x;
			const dy = e.changedTouches[0].clientY - start.y;
			const quick = Date.now() - start.t < TAP_MAX_MS;
			const s = start;
			start = null;
			if (Math.abs(dx) >= SWIPE_MIN_PX && Math.abs(dx) > Math.abs(dy) * 1.5) {
				this.host.tap(dx < 0 ? 'next' : 'prev');
				return;
			}
			if (!quick || Math.hypot(dx, dy) > TAP_MAX_MOVE_PX) return;
			if ((e.target as Element | null)?.closest?.('a')) return; // let links work
			if (contents.window.getSelection()?.toString()) return;
			// The book's iframe is as wide as all of the chapter's columns and is scrolled sideways
			// inside the stage, so a position inside it must be mapped to the visible stage.
			const frame = contents.window.frameElement as HTMLElement | null;
			const offset = frame?.getBoundingClientRect().left ?? 0;
			const stage = this.el.getBoundingClientRect();
			const x = (offset + s.x - stage.left) / (stage.width || 1);
			this.host.tap(x < 0.3 ? 'prev' : x > 0.7 ? 'next' : 'center');
		});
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

	goToLocator(locator: string) {
		void this.rendition.display(locator).catch(() => {});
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
		try {
			this.rendition?.destroy();
			this.book?.destroy();
		} catch {
			/* already torn down */
		}
	}
}
