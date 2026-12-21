// The legacy build brings along the newest JavaScript features it uses. The other one shows blank
// pages in browsers that are only a few months old.
import * as pdfjs from 'pdfjs-dist/legacy/build/pdf.mjs';
import type { PDFDocumentProxy, PDFPageProxy, RenderTask } from 'pdfjs-dist';
import workerUrl from 'pdfjs-dist/legacy/build/pdf.worker.min.mjs?url';
import 'pdfjs-dist/web/pdf_viewer.css';
import './pdf.css';
import { excerpt, findMatches } from './match.js';
import {
	ZOOM,
	type EngineHost,
	type HighlightColor,
	type ReaderEngine,
	type ReaderSettings,
	type SearchHit,
	type TocItem
} from './types.js';

pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;

/* eslint-disable @typescript-eslint/no-explicit-any -- pdf.js destination arrays are untyped */

const GAP = 10;
const PAD_Y = 12;
const SIDE_PAD = 8;
const PAGES_AHEAD = '150%'; // render this far beyond the viewport
const KEEP_RENDERED = 4; // pages kept beyond the rendered window before freeing their canvases
const MAX_CANVAS_PIXELS = 16_000_000;
const MAX_PARALLEL_RENDERS = 2;
const FLASH_MS = 4000;

/** A page's text, with where each run of it is drawn (as a fraction of the page height). */
interface PageText {
	text: string;
	runs: { start: number; y: number }[];
}

interface Slot {
	i: number; // zero-based
	el: HTMLDivElement;
	w: number; // PDF user-space size
	h: number;
	renderedKey: string | null;
	gen: number; // bumped when released, so an in-flight render can tell it is stale
	task: RenderTask | null;
	busy: boolean;
}

const LOCATOR = /^p(\d+)@(\d(?:\.\d+)?)$/;

export class PdfEngine implements ReaderEngine {
	readonly kind = 'pdf' as const;
	private pdf!: PDFDocumentProxy;
	private loading?: ReturnType<typeof pdfjs.getDocument>;
	private scroller: HTMLDivElement;
	private pagesEl: HTMLDivElement;
	private slots: Slot[] = [];
	private tops: number[] = []; // scroll offset of each page's top
	private heights: number[] = [];
	private scale = 1;
	private zoom: number;
	private settings: ReaderSettings;
	private visible = new Set<number>();
	private io?: IntersectionObserver;
	private ro?: ResizeObserver;
	private pumpQueued = false;
	private renders = 0;
	private scrollQueued = false;
	private restoring = true;
	private destroyed = false;
	private dests = new Map<string, any>();
	private zoomTimer: ReturnType<typeof setTimeout> | null = null;
	private lastWidth = 0;
	private texts = new Map<number, PageText>();
	private flashed: { i: number; el: HTMLDivElement; timer: ReturnType<typeof setTimeout> } | null =
		null;

	constructor(
		private el: HTMLElement,
		private url: string,
		private host: EngineHost,
		settings: ReaderSettings
	) {
		this.settings = { ...settings };
		this.zoom = settings.zoom;
		this.scroller = document.createElement('div');
		this.scroller.className = 'pdf-scroller';
		this.scroller.tabIndex = 0;
		this.scroller.dataset.theme = settings.theme;
		this.pagesEl = document.createElement('div');
		this.pagesEl.className = 'pdf-pages';
		this.scroller.append(this.pagesEl);
		this.el.append(this.scroller);
	}

	get pageCount() {
		return this.slots.length;
	}

	async open(initial: string | null): Promise<void> {
		const task = (this.loading = pdfjs.getDocument({
			url: this.url,
			cMapUrl: '/pdfjs/cmaps/',
			cMapPacked: true,
			standardFontDataUrl: '/pdfjs/standard_fonts/',
			wasmUrl: '/pdfjs/wasm/',
			iccUrl: '/pdfjs/iccs/'
		}));
		this.pdf = await task.promise;
		if (this.destroyed) return;

		const first = await this.pdf.getPage(1);
		const v = first.getViewport({ scale: 1 });
		for (let i = 0; i < this.pdf.numPages; i++) {
			const el = document.createElement('div');
			el.className = 'pdf-page';
			el.dataset.i = String(i);
			this.slots.push({ i, el, w: v.width, h: v.height, renderedKey: null, gen: 0, task: null, busy: false });
			this.pagesEl.append(el);
		}
		first.cleanup();
		this.layout();

		this.io = new IntersectionObserver(
			(entries) => {
				for (const e of entries) {
					const i = Number((e.target as HTMLElement).dataset.i);
					if (e.isIntersecting) this.visible.add(i);
					else this.visible.delete(i);
				}
				this.queuePump();
			},
			{ root: this.scroller, rootMargin: `${PAGES_AHEAD} 0px` }
		);
		for (const s of this.slots) this.io.observe(s.el);

		this.scroller.addEventListener('scroll', () => this.onScroll(), { passive: true });
		this.wireInput();
		this.lastWidth = this.scroller.clientWidth;
		this.ro = new ResizeObserver(() => {
			// Rotating a phone or resizing the window changes fit-to-width.
			if (this.scroller.clientWidth !== this.lastWidth) {
				this.lastWidth = this.scroller.clientWidth;
				this.relayout();
			}
		});
		this.ro.observe(this.scroller);

		const m = initial ? LOCATOR.exec(initial) : null;
		if (m) this.scrollToPage(Math.min(Number(m[1]), this.slots.length) - 1, Number(m[2]));
		this.restoring = false;
		this.scroller.focus({ preventScroll: true });
		this.emitPosition();

		void this.measureAll();
		// The pages are ready to read now; don't keep them behind the loading screen for the outline.
		void this.loadOutline().then((toc) => {
			if (!this.destroyed) this.host.contents(toc);
		});
	}

	// ---- layout ----------------------------------------------------------------------

	/** Common scale for every page: page 1 fits the width at zoom 1. */
	private layout() {
		const avail = Math.max(120, this.scroller.clientWidth - SIDE_PAD * 2);
		this.scale = (avail / this.slots[0].w) * this.zoom;
		let y = PAD_Y;
		this.tops = [];
		this.heights = [];
		for (const s of this.slots) {
			const w = s.w * this.scale;
			const h = s.h * this.scale;
			s.el.style.width = `${w}px`;
			s.el.style.height = `${h}px`;
			this.tops.push(y);
			this.heights.push(h);
			y += h + GAP;
		}
	}

	private anchor() {
		const i = this.pageAt(this.scroller.scrollTop);
		const frac = (this.scroller.scrollTop - this.tops[i]) / this.heights[i];
		return { i, frac: Math.min(1, Math.max(0, frac)) };
	}

	/** Re-lay out, then put the reader back on the same page and offset. */
	private relayout() {
		const a = this.anchor();
		this.restoring = true;
		this.layout();
		this.scrollToPage(a.i, a.frac);
		this.restoring = false;
		this.queuePump();
	}

	private pageAt(scrollTop: number): number {
		let lo = 0;
		let hi = this.tops.length - 1;
		while (lo < hi) {
			const mid = (lo + hi + 1) >> 1;
			if (this.tops[mid] <= scrollTop + 1) lo = mid;
			else hi = mid - 1;
		}
		return lo;
	}

	private scrollToPage(i: number, frac = 0) {
		i = Math.min(this.slots.length - 1, Math.max(0, i));
		this.scroller.scrollTop = this.tops[i] + this.heights[i] * frac;
	}

	/** Pages can differ in size; learn the real sizes in the background without blocking. */
	private async measureAll() {
		const CHUNK = 40;
		for (let start = 1; start < this.slots.length; start += CHUNK) {
			const end = Math.min(start + CHUNK, this.slots.length);
			let changed = false;
			await Promise.all(
				Array.from({ length: end - start }, async (_, k) => {
					const page = await this.pdf.getPage(start + k + 1);
					const v = page.getViewport({ scale: 1 });
					const s = this.slots[start + k];
					if (Math.abs(s.w - v.width) > 0.5 || Math.abs(s.h - v.height) > 0.5) {
						s.w = v.width;
						s.h = v.height;
						changed = true;
					}
					page.cleanup();
				})
			).catch(() => {});
			if (this.destroyed) return;
			if (changed) this.relayout();
			await new Promise((r) => setTimeout(r, 0)); // let the UI breathe between chunks
		}
	}

	// ---- rendering -------------------------------------------------------------------

	private queuePump() {
		if (this.pumpQueued || this.destroyed) return;
		this.pumpQueued = true;
		requestAnimationFrame(() => {
			this.pumpQueued = false;
			this.pump();
		});
	}

	private key(): string {
		return `${this.scale.toFixed(3)}@${Math.min(window.devicePixelRatio || 1, 2)}`;
	}

	private pump() {
		if (this.destroyed || this.zoomTimer) return;
		const centre = this.pageAt(this.scroller.scrollTop + this.scroller.clientHeight / 2);
		const wanted = [...this.visible].sort((a, b) => Math.abs(a - centre) - Math.abs(b - centre));
		const key = this.key();
		for (const i of wanted) {
			if (this.renders >= MAX_PARALLEL_RENDERS) break;
			const s = this.slots[i];
			if (!s.busy && s.renderedKey !== key) void this.render(s, key);
		}
		// Free the memory of pages far from the viewport; stop renders nobody is waiting for.
		const lo = Math.min(...this.visible, centre) - KEEP_RENDERED;
		const hi = Math.max(...this.visible, centre) + KEEP_RENDERED;
		for (const s of this.slots) {
			if ((s.renderedKey || s.busy) && (s.i < lo || s.i > hi)) this.release(s);
		}
	}

	private release(s: Slot) {
		s.gen++;
		s.task?.cancel();
		s.task = null;
		s.renderedKey = null;
		s.el.replaceChildren();
	}

	private async render(s: Slot, key: string) {
		s.busy = true;
		this.renders++;
		const scale = this.scale;
		const gen = s.gen;
		try {
			const page: PDFPageProxy = await this.pdf.getPage(s.i + 1);
			if (gen !== s.gen) return;
			const viewport = page.getViewport({ scale });
			let dpr = Math.min(window.devicePixelRatio || 1, 2);
			while (viewport.width * viewport.height * dpr * dpr > MAX_CANVAS_PIXELS && dpr > 0.5) dpr *= 0.85;

			const canvas = document.createElement('canvas');
			canvas.width = Math.floor(viewport.width * dpr);
			canvas.height = Math.floor(viewport.height * dpr);
			s.task = page.render({
				canvas,
				viewport,
				transform: dpr === 1 ? undefined : [dpr, 0, 0, dpr, 0, 0],
				background: 'rgb(255,255,255)'
			});
			await s.task.promise;
			if (this.destroyed || scale !== this.scale || gen !== s.gen) return; // zoomed meanwhile; re-render below

			const text = document.createElement('div');
			text.className = 'textLayer';
			s.el.style.setProperty('--total-scale-factor', String(scale));
			s.el.style.setProperty('--scale-factor', String(scale));
			s.el.replaceChildren(canvas, text);
			if (this.flashed?.i === s.i) s.el.append(this.flashed.el);
			s.renderedKey = key;
			void new pdfjs.TextLayer({
				textContentSource: page.streamTextContent(),
				container: text,
				viewport
			})
				.render()
				.catch(() => {});
			page.cleanup();
		} catch (e: any) {
			if (e?.name !== 'RenderingCancelledException') console.warn('PDF page render failed', e);
		} finally {
			s.busy = false;
			s.task = null;
			this.renders--;
			this.queuePump();
		}
	}

	// ---- position & navigation -------------------------------------------------------

	private onScroll() {
		if (this.scrollQueued || this.restoring) return;
		this.scrollQueued = true;
		requestAnimationFrame(() => {
			this.scrollQueued = false;
			this.emitPosition();
			this.queuePump();
		});
	}

	private emitPosition() {
		if (!this.slots.length) return;
		const { i, frac } = this.anchor();
		const n = this.slots.length;
		this.host.position({
			locator: `p${i + 1}@${frac.toFixed(3)}`,
			// The top of the screen never reaches the end of the last page, so the bottom counts.
			percent: this.atEnd() ? 100 : Math.min(100, ((i + frac) / n) * 100),
			label: `Page ${i + 1} / ${n}`
		});
	}

	private atEnd(): boolean {
		const s = this.scroller;
		return s.scrollTop + s.clientHeight >= s.scrollHeight - 1;
	}

	async goToLocator(locator: string) {
		const m = LOCATOR.exec(locator);
		if (m) this.scrollToPage(Number(m[1]) - 1, Number(m[2]));
		// Positions are reported from an animation frame after the scroll; wait for that.
		await new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r())));
	}

	isHere(locator: string): boolean {
		const m = LOCATOR.exec(locator);
		return !!m && this.slots.length > 0 && Number(m[1]) === this.anchor().i + 1;
	}

	private async pageText(i: number): Promise<PageText> {
		const cached = this.texts.get(i);
		if (cached) return cached;
		const page = await this.pdf.getPage(i + 1);
		const viewport = page.getViewport({ scale: 1 });
		const content = await page.getTextContent();
		const out: PageText = { text: '', runs: [] };
		for (const item of content.items) {
			if (!('str' in item)) continue;
			const [, y] = viewport.convertToViewportPoint(item.transform[4], item.transform[5]);
			out.runs.push({ start: out.text.length, y: Math.min(1, Math.max(0, y / viewport.height)) });
			out.text += item.str + (item.hasEOL ? '\n' : '');
		}
		// Not while it is being drawn: cleanup would pull resources out from under the render.
		if (!this.slots[i].busy) page.cleanup();
		this.texts.set(i, out);
		return out;
	}

	async *search(query: string, signal: AbortSignal): AsyncGenerator<SearchHit[]> {
		const n = this.slots.length;
		for (let i = 0; i < n; i++) {
			if (signal.aborted || this.destroyed) return;
			let page: PageText;
			try {
				page = await this.pageText(i);
			} catch {
				continue; // one unreadable page shouldn't end the search
			}
			const hits: SearchHit[] = findMatches(page.text, query).map((m) => {
				const run = page.runs.findLast((r) => r.start <= m.start);
				const y = run?.y ?? 0;
				return {
					// A little above the match, so it doesn't land under the toolbar.
					locator: `p${i + 1}@${Math.min(0.999, Math.max(0, y - 0.15)).toFixed(3)}`,
					label: `Page ${i + 1}`,
					...excerpt(page.text, m.start, m.end)
				};
			});
			yield hits;
		}
	}

	flash(hit: SearchHit) {
		this.unflash();
		const m = LOCATOR.exec(hit.locator);
		const slot = m && this.slots[Number(m[1]) - 1];
		if (!m || !slot) return;
		const el = document.createElement('div');
		el.className = 'pdf-flash';
		el.style.top = `${Math.min(97, (Number(m[2]) + (Number(m[2]) > 0 ? 0.15 : 0.05)) * 100)}%`;
		slot.el.append(el);
		this.flashed = { i: slot.i, el, timer: setTimeout(() => this.unflash(), FLASH_MS) };
	}

	private unflash() {
		if (!this.flashed) return;
		clearTimeout(this.flashed.timer);
		this.flashed.el.remove();
		this.flashed = null;
	}

	// Highlighting is EPUB-only for now.
	setHighlights(_list: { locator: string; color: HighlightColor }[]) {}
	clearSelection() {}

	goToPage(n: number) {
		if (Number.isFinite(n)) this.scrollToPage(Math.round(n) - 1);
	}

	goToPercent(percent: number) {
		const t = (Math.min(100, Math.max(0, percent)) / 100) * this.slots.length;
		const i = Math.min(this.slots.length - 1, Math.floor(t));
		this.scrollToPage(i, t - i);
	}

	next() {
		this.scrollToPage(this.anchor().i + 1);
	}

	prev() {
		const a = this.anchor();
		// First go to the top of the current page, then to the one before it.
		this.scrollToPage(a.frac > 0.03 ? a.i : a.i - 1);
	}

	private async loadOutline(): Promise<TocItem[]> {
		const toc: TocItem[] = [];
		try {
			const outline = await this.pdf.getOutline();
			const walk = (items: any[], depth: number) => {
				for (const it of items ?? []) {
					const id = String(toc.length);
					this.dests.set(id, it.dest);
					toc.push({ id, label: String(it.title ?? '').trim() || 'Untitled', depth });
					if (depth < 4) walk(it.items, depth + 1);
				}
			};
			walk(outline ?? [], 0);
		} catch {
			/* a broken outline just means no table of contents */
		}
		return toc;
	}

	goTo(tocId: string) {
		void this.resolveDest(this.dests.get(tocId)).then((i) => {
			if (i !== null && !this.destroyed) this.scrollToPage(i);
		});
	}

	private async resolveDest(dest: any): Promise<number | null> {
		try {
			const arr = typeof dest === 'string' ? await this.pdf.getDestination(dest) : dest;
			if (!Array.isArray(arr)) return null;
			const ref = arr[0];
			return typeof ref === 'object' && ref ? await this.pdf.getPageIndex(ref) : Number(ref);
		} catch {
			return null;
		}
	}

	// ---- zoom ------------------------------------------------------------------------

	apply(next: ReaderSettings) {
		this.scroller.dataset.theme = next.theme;
		const zoomChanged = Math.abs(next.zoom - this.zoom) > 0.001;
		this.settings = { ...next };
		if (zoomChanged) this.setZoom(next.zoom, false);
	}

	private setZoom(z: number, notify = true) {
		this.zoom = Math.round(Math.min(ZOOM.max, Math.max(ZOOM.min, z)) * 100) / 100;
		this.relayout();
		// Rendering at every step of a pinch or trackpad gesture would thrash; wait until it settles.
		if (this.zoomTimer) clearTimeout(this.zoomTimer);
		this.zoomTimer = setTimeout(() => {
			this.zoomTimer = null;
			this.queuePump();
		}, 150);
		if (notify) this.host.zoomChanged(this.zoom);
	}

	private wireInput() {
		// Ctrl/⌘ + wheel (and trackpad pinch, which browsers report as ctrl+wheel) zooms.
		this.scroller.addEventListener(
			'wheel',
			(e) => {
				if (!e.ctrlKey && !e.metaKey) return;
				e.preventDefault();
				this.setZoom(this.zoom * Math.exp(-e.deltaY * 0.002));
			},
			{ passive: false }
		);

		let pinch: { d0: number; z0: number; k: number } | null = null;
		// A short, still, one-finger touch toggles the toolbars. Touch only: mouse clicks don't.
		let tap: { x: number; y: number; t: number } | null = null;
		const dist = (t: TouchList) => Math.hypot(t[0].clientX - t[1].clientX, t[0].clientY - t[1].clientY);
		this.scroller.addEventListener(
			'touchstart',
			(e) => {
				if (e.touches.length === 2) pinch = { d0: dist(e.touches), z0: this.zoom, k: 1 };
				tap =
					e.touches.length === 1
						? { x: e.touches[0].clientX, y: e.touches[0].clientY, t: Date.now() }
						: null;
			},
			{ passive: true }
		);
		this.scroller.addEventListener(
			'touchmove',
			(e) => {
				if (tap && Math.hypot(e.touches[0].clientX - tap.x, e.touches[0].clientY - tap.y) > 10)
					tap = null;
				if (!pinch || e.touches.length !== 2) return;
				e.preventDefault();
				// Live feedback is a cheap CSS scale; the real re-layout happens when fingers lift.
				pinch.k = Math.min(ZOOM.max / pinch.z0, Math.max(ZOOM.min / pinch.z0, dist(e.touches) / pinch.d0));
				const rect = this.scroller.getBoundingClientRect();
				const cx = (e.touches[0].clientX + e.touches[1].clientX) / 2 - rect.left + this.scroller.scrollLeft;
				const cy = (e.touches[0].clientY + e.touches[1].clientY) / 2 - rect.top + this.scroller.scrollTop;
				this.pagesEl.style.transformOrigin = `${cx}px ${cy}px`;
				this.pagesEl.style.transform = `scale(${pinch.k})`;
			},
			{ passive: false }
		);
		const end = (e: TouchEvent) => {
			if (!pinch || e.touches.length >= 2) return;
			const { z0, k } = pinch;
			pinch = null;
			this.pagesEl.style.transform = '';
			this.pagesEl.style.transformOrigin = '';
			if (Math.abs(k - 1) > 0.02) this.setZoom(z0 * k);
		};
		this.scroller.addEventListener('touchend', end);
		this.scroller.addEventListener('touchend', (e) => {
			const t = tap;
			tap = null;
			if (!t || e.touches.length || Date.now() - t.t > 450) return;
			if (window.getSelection()?.toString()) return;
			this.host.tap('center');
		});
		this.scroller.addEventListener('touchcancel', (e) => {
			tap = null;
			end(e);
		});
	}

	destroy() {
		this.destroyed = true;
		if (this.zoomTimer) clearTimeout(this.zoomTimer);
		this.unflash();
		this.io?.disconnect();
		this.ro?.disconnect();
		for (const s of this.slots) s.task?.cancel();
		void this.loading?.destroy();
		this.scroller.remove();
	}
}
