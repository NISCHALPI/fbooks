export type Theme = 'light' | 'sepia' | 'dark';

export interface ReaderSettings {
	theme: Theme;
	/** EPUB text size, percent of the book's own size. */
	fontScale: number;
	/** PDF zoom, 1 = fit to width. */
	zoom: number;
}

export interface TocItem {
	id: string;
	label: string;
	depth: number;
}

export interface Position {
	/** Opaque to the server: an EPUB CFI, or `p<page>@<fraction>` for a PDF. */
	locator: string;
	/** 0–100 */
	percent: number;
	/** Short human label, e.g. a chapter name or "Page 12 / 340". */
	label: string;
}

export type HighlightColor = 'yellow' | 'green' | 'blue' | 'pink';

export const HIGHLIGHT_COLORS: Record<HighlightColor, string> = {
	yellow: '#f5c400',
	green: '#3fb950',
	blue: '#3b82f6',
	pink: '#ec4899'
};

/** Text the reader has selected: where it is, plus the words themselves. */
export interface TextSelection extends Position {
	quote: string;
}

export interface SearchHit {
	/** Where to jump to show this match. */
	locator: string;
	label: string;
	before: string;
	match: string;
	after: string;
}

/** What an engine needs from the shell around it. */
export interface EngineHost {
	position(p: Position): void;
	selection(sel: TextSelection | null): void;
	tap(zone: 'prev' | 'center' | 'next'): void;
	/** A key pressed inside an engine-owned frame. Return true if handled. */
	key(e: KeyboardEvent): boolean;
	/** The engine changed the zoom itself (pinch / ctrl+wheel). */
	zoomChanged(zoom: number): void;
	/** The table of contents. It may come after the book is showing: a PDF's outline loads late. */
	contents(items: TocItem[]): void;
}

export interface ReaderEngine {
	readonly kind: 'epub' | 'pdf';
	/** Resolves once the book is showing; the contents come through the host. */
	open(initial: string | null): Promise<void>;
	/** Resolves once the book is showing that place. */
	goToLocator(locator: string): Promise<void>;
	goTo(tocId: string): void;
	/** Is this saved position on the page currently shown? */
	isHere(locator: string): boolean;
	setHighlights(list: { locator: string; color: HighlightColor }[]): void;
	clearSelection(): void;
	/** Matches in reading order, in batches as they are found. */
	search(query: string, signal: AbortSignal): AsyncGenerator<SearchHit[]>;
	/** Briefly point out a search result, after jumping to it. */
	flash(hit: SearchHit): void;
	next(): void;
	prev(): void;
	goToPercent(percent: number): void;
	apply(settings: ReaderSettings): void;
	destroy(): void;
}

export const THEMES: Record<Theme, { bg: string; fg: string; label: string }> = {
	light: { bg: '#ffffff', fg: '#1a1a1a', label: 'Light' },
	sepia: { bg: '#f4ecd8', fg: '#4a3b2a', label: 'Sepia' },
	dark: { bg: '#17171b', fg: '#d8d8dc', label: 'Dark' }
};

export const FONT_SCALE = { min: 70, max: 250, step: 10, default: 100 };
export const ZOOM = { min: 0.5, max: 4, default: 1 };
