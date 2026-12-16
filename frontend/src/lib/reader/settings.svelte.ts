import { FONT_SCALE, ZOOM, type ReaderSettings, type Theme } from './types.js';

const KEY = 'fbooks.reader.settings';

function systemTheme(): Theme {
	return typeof matchMedia === 'function' && matchMedia('(prefers-color-scheme: dark)').matches
		? 'dark'
		: 'light';
}

const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));

/** Reader preferences, shared by every book and remembered on this device. */
export class ReaderPrefs implements ReaderSettings {
	theme = $state<Theme>('light');
	fontScale = $state(FONT_SCALE.default);
	zoom = $state(ZOOM.default);

	constructor() {
		this.theme = systemTheme();
		try {
			const saved = JSON.parse(localStorage.getItem(KEY) ?? '{}');
			if (saved.theme in { light: 1, sepia: 1, dark: 1 }) this.theme = saved.theme;
			if (Number.isFinite(saved.fontScale))
				this.fontScale = clamp(saved.fontScale, FONT_SCALE.min, FONT_SCALE.max);
			if (Number.isFinite(saved.zoom)) this.zoom = clamp(saved.zoom, ZOOM.min, ZOOM.max);
		} catch {
			/* private mode or corrupt value: keep defaults */
		}
	}

	snapshot(): ReaderSettings {
		return { theme: this.theme, fontScale: this.fontScale, zoom: this.zoom };
	}

	save() {
		try {
			localStorage.setItem(KEY, JSON.stringify(this.snapshot()));
		} catch {
			/* storage full or unavailable: preferences just won't persist */
		}
	}

	setFontScale(n: number) {
		this.fontScale = clamp(Math.round(n), FONT_SCALE.min, FONT_SCALE.max);
	}

	setZoom(z: number) {
		this.zoom = clamp(Math.round(z * 100) / 100, ZOOM.min, ZOOM.max);
	}
}
