/** A press on the layer over the book, in window coordinates. */
interface Press {
	id: number;
	x: number;
	y: number;
	at: number;
	/** Set once the press is selecting text rather than turning a page. */
	selecting: boolean;
	/** The press put away an earlier selection, which is all it should do. */
	dismissing: boolean;
	hold: ReturnType<typeof setTimeout> | null;
}

export interface ShieldHost {
	/** The chapter frames now showing. */
	frames(): { contents: any; frame: HTMLElement }[]; // eslint-disable-line @typescript-eslint/no-explicit-any
	/** A finished touch that wasn't a selection or a link. */
	touch(from: { x: number; y: number }, to: { x: number; y: number }, ms: number): void;
	hasSelection(): boolean;
	clearSelection(): void;
}

const HOLD_MS = 500;
const STILL_PX = 10;

/**
 * Whether listeners we add inside a sandboxed frame are called. In Safari (WebKit) they aren't
 * unless the frame may run scripts, which a book must never do.
 */
export function framesCallListeners(): boolean {
	const frame = document.createElement('iframe');
	frame.setAttribute('sandbox', 'allow-same-origin');
	frame.style.display = 'none';
	document.body.append(frame);
	let called = false;
	frame.contentDocument?.addEventListener('fbooks-probe', () => (called = true));
	frame.contentDocument?.dispatchEvent(new Event('fbooks-probe'));
	frame.remove();
	return called;
}

/**
 * For browsers where the book's frame can't tell us about input: a clear layer over the book that
 * takes it instead. It follows links and selects text by reaching into the frame, which is allowed
 * from outside, so the frame's sandbox stays as strict as everywhere else.
 */
export class Shield {
	private el: HTMLDivElement;
	private press: Press | null = null;
	private byMouse = false;

	constructor(
		stage: HTMLElement,
		private host: ShieldHost
	) {
		this.el = document.createElement('div');
		this.el.dataset.testid = 'shield';
		this.el.style.cssText =
			'position:absolute;inset:0;z-index:1;cursor:text;touch-action:pinch-zoom;' +
			'user-select:none;-webkit-user-select:none;-webkit-touch-callout:none';
		this.el.addEventListener('pointerdown', (e) => this.down(e));
		this.el.addEventListener('pointermove', (e) => this.move(e));
		this.el.addEventListener('pointerup', (e) => this.up(e));
		this.el.addEventListener('pointercancel', () => this.end());
		this.el.addEventListener('dblclick', (e) => {
			// Two quick taps are two page turns.
			if (this.byMouse && this.selectWord(e.clientX, e.clientY)) this.announce(e.clientX, e.clientY);
		});
		this.el.addEventListener('contextmenu', (e) => e.preventDefault());
		document.addEventListener('copy', this.copy);
		stage.append(this.el);
	}

	/** The chapter under a point, with the point as that chapter's document sees it. */
	private at(x: number, y: number) {
		for (const { contents, frame } of this.host.frames()) {
			const box = frame.getBoundingClientRect();
			if (x >= box.left && x < box.right && y >= box.top && y < box.bottom)
				return { contents, doc: contents.document as Document, x: x - box.left, y: y - box.top };
		}
		return null;
	}

	private caret(x: number, y: number) {
		const hit = this.at(x, y);
		const range = hit?.doc.caretRangeFromPoint(hit.x, hit.y);
		return hit && range ? { doc: hit.doc, node: range.startContainer, offset: range.startOffset } : null;
	}

	private selectWord(x: number, y: number): boolean {
		const caret = this.caret(x, y);
		const selection = caret?.doc.getSelection();
		if (!caret || !selection) return false;
		selection.collapse(caret.node, caret.offset);
		selection.modify('move', 'backward', 'word');
		selection.modify('extend', 'forward', 'word');
		return !selection.isCollapsed;
	}

	private announce(x: number, y: number) {
		const contents = (this.at(x, y) ?? { contents: this.host.frames()[0]?.contents }).contents;
		contents?.triggerSelectedEvent(contents.window.getSelection());
	}

	private down(e: PointerEvent) {
		if (e.button !== 0) return;
		if (!e.isPrimary) return this.end(); // a second finger: a pinch, not a page turn
		this.end();
		const dismissing = this.host.hasSelection();
		if (dismissing) this.host.clearSelection();
		const press: Press = {
			id: e.pointerId,
			x: e.clientX,
			y: e.clientY,
			at: Date.now(),
			selecting: false,
			dismissing,
			hold: null
		};
		this.byMouse = e.pointerType === 'mouse';
		if (this.byMouse) {
			const caret = this.caret(press.x, press.y);
			if (caret) caret.doc.getSelection()?.collapse(caret.node, caret.offset);
		} else {
			press.hold = setTimeout(() => {
				press.hold = null;
				press.selecting = this.selectWord(press.x, press.y);
			}, HOLD_MS);
		}
		this.press = press;
		this.el.setPointerCapture?.(e.pointerId);
	}

	private move(e: PointerEvent) {
		const p = this.press;
		if (!p || p.id !== e.pointerId) return;
		const moved = Math.hypot(e.clientX - p.x, e.clientY - p.y);
		if (e.pointerType === 'mouse') p.selecting ||= moved > 3;
		else if (p.hold && moved > STILL_PX) {
			clearTimeout(p.hold); // a swipe
			p.hold = null;
		}
		if (!p.selecting || moved <= 3) return;
		const caret = this.caret(e.clientX, e.clientY);
		const selection = caret?.doc.getSelection();
		if (caret && selection?.rangeCount) selection.extend(caret.node, caret.offset);
	}

	private up(e: PointerEvent) {
		const p = this.press;
		if (!p || p.id !== e.pointerId) return;
		this.end();
		if (p.selecting) return this.announce(e.clientX, e.clientY);
		if (p.dismissing) return;
		const still = Math.hypot(e.clientX - p.x, e.clientY - p.y) <= STILL_PX;
		if (still) {
			const hit = this.at(e.clientX, e.clientY);
			const link = hit?.doc.elementFromPoint(hit.x, hit.y)?.closest<HTMLElement>('a[href]');
			if (link) return this.follow(link, e);
		}
		if (e.pointerType !== 'mouse')
			this.host.touch({ x: p.x, y: p.y }, { x: e.clientX, y: e.clientY }, Date.now() - p.at);
	}

	/**
	 * epub.js puts the jump to another chapter in `onclick`, but only on links within the book. On
	 * any other link a handler there would be the book's own, which must not run.
	 */
	private follow(link: HTMLElement, e: PointerEvent) {
		const href = link.getAttribute('href') ?? '';
		if (!href.startsWith('mailto:') && !href.includes('://')) link.onclick?.(e);
	}

	private end() {
		if (this.press?.hold) clearTimeout(this.press.hold);
		this.press = null;
	}

	/** The selection is in the frame but the keyboard is out here, so copying needs a hand. */
	private copy = (e: ClipboardEvent) => {
		if (!this.host.hasSelection() || window.getSelection()?.toString()) return;
		for (const { contents } of this.host.frames()) {
			const text = String(contents.window.getSelection() ?? '');
			if (!text) continue;
			e.clipboardData?.setData('text/plain', text);
			e.preventDefault();
			return;
		}
	};

	destroy() {
		this.end();
		document.removeEventListener('copy', this.copy);
		this.el.remove();
	}
}
