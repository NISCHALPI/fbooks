// `use:tip={'Search'}` or `use:tip={{ text: 'Search', keys: 'Ctrl K' }}`: a styled hint shown on
// hover (after a short pause) and on keyboard focus. It's visual only — the element still needs its
// own accessible name (aria-label or text), which is what screen readers announce.
import type { Action } from 'svelte/action';

type Tip = string | { text: string; keys?: string } | null | undefined;

let shown: HTMLElement | null = null;
const hideShown = () => {
	shown?.remove();
	shown = null;
};

export const tip: Action<HTMLElement, Tip> = (node, initial) => {
	let value = initial;
	let timer: ReturnType<typeof setTimeout> | undefined;

	function show() {
		if (!value) return;
		const { text, keys } = typeof value === 'string' ? { text: value, keys: undefined } : value;
		hideShown();
		const el = document.createElement('div');
		el.className = 'tooltip';
		el.setAttribute('aria-hidden', 'true');
		el.textContent = text;
		if (keys) {
			const k = document.createElement('kbd');
			k.textContent = keys;
			el.append(k);
		}
		document.body.append(el);
		const r = node.getBoundingClientRect();
		const t = el.getBoundingClientRect();
		const below = r.top - t.height - 8 < 4;
		const left = Math.min(Math.max(4, r.left + r.width / 2 - t.width / 2), innerWidth - t.width - 4);
		el.style.left = `${left}px`;
		el.style.top = `${below ? r.bottom + 8 : r.top - t.height - 8}px`;
		el.dataset.side = below ? 'below' : 'above';
		shown = el;
	}
	function enter(e: PointerEvent) {
		if (e.pointerType === 'touch') return; // a long-press tooltip would fight the tap
		clearTimeout(timer);
		timer = setTimeout(show, 350);
	}
	function focus() {
		if (node.matches(':focus-visible')) show();
	}
	function leave() {
		clearTimeout(timer);
		hideShown();
	}
	function key(e: KeyboardEvent) {
		if (e.key === 'Escape') leave();
	}

	node.addEventListener('pointerenter', enter);
	node.addEventListener('pointerleave', leave);
	node.addEventListener('pointerdown', leave);
	node.addEventListener('focus', focus);
	node.addEventListener('blur', leave);
	node.addEventListener('keydown', key);
	return {
		update(v) {
			value = v;
		},
		destroy() {
			leave();
			node.removeEventListener('pointerenter', enter);
			node.removeEventListener('pointerleave', leave);
			node.removeEventListener('pointerdown', leave);
			node.removeEventListener('focus', focus);
			node.removeEventListener('blur', leave);
			node.removeEventListener('keydown', key);
		}
	};
};
