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

/** What an engine needs from the shell around it. */
export interface EngineHost {
	position(p: Position): void;
	tap(zone: 'prev' | 'center' | 'next'): void;
	/** A key pressed inside an engine-owned frame. Return true if handled. */
	key(e: KeyboardEvent): boolean;
	/** The engine changed the zoom itself (pinch / ctrl+wheel). */
	zoomChanged(zoom: number): void;
}

export interface ReaderEngine {
	readonly kind: 'epub' | 'pdf';
	open(initial: string | null): Promise<TocItem[]>;
	goToLocator(locator: string): void;
	goTo(tocId: string): void;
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
