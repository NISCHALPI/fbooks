/**
 * Every occurrence of `query` in `text`, ignoring case and treating any run of whitespace as
 * equal. Offsets are into the original text, so they can be turned back into DOM ranges.
 */
export function findMatches(text: string, query: string): { start: number; end: number }[] {
	const words = query.trim().split(/\s+/).filter(Boolean);
	if (!words.length) return [];
	const re = new RegExp(
		words.map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('\\s+'),
		'giu'
	);
	return Array.from(text.matchAll(re), (m) => ({ start: m.index, end: m.index + m[0].length }));
}

const CONTEXT = 60;
const squash = (s: string) => s.replace(/\s+/g, ' ');

export function excerpt(text: string, start: number, end: number) {
	const from = Math.max(0, start - CONTEXT);
	const to = Math.min(text.length, end + CONTEXT);
	return {
		before: (from > 0 ? '…' : '') + squash(text.slice(from, start)),
		match: squash(text.slice(start, end)),
		after: squash(text.slice(end, to)) + (to < text.length ? '…' : '')
	};
}
