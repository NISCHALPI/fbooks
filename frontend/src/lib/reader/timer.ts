/**
 * Counts time actually spent reading a book: only while the tab is visible and the reader has
 * done something in the last few minutes. Saves the running total for the session, so a repeated
 * or retried save never counts anything twice.
 */
const IDLE_MS = 5 * 60_000;
const START_AFTER_S = 5; // opening a book by mistake isn't a reading session
const SAVE_EVERY_S = 30;

const localDay = () => new Date().toDateString();

export class ReadingTimer {
	private seconds = 0;
	private saved = 0;
	private id: Promise<number | null> | null = null;
	private day = localDay();
	private lastActive = Date.now();
	private lastTick = Date.now();
	private interval: ReturnType<typeof setInterval> | null = null;

	constructor(private bookId: string) {}

	start() {
		if (this.interval) return;
		this.lastActive = this.lastTick = Date.now();
		this.interval = setInterval(() => this.tick(), 1000);
		for (const e of ['keydown', 'pointerdown', 'wheel', 'touchstart'])
			window.addEventListener(e, this.active, { capture: true, passive: true });
		document.addEventListener('visibilitychange', this.visibility);
		window.addEventListener('pagehide', this.flush);
	}

	/** Something that shows the reader is there, such as a page turn inside the book's frame. */
	active = () => {
		this.lastActive = Date.now();
	};

	private visibility = () => {
		if (document.visibilityState === 'hidden') this.flush();
		else this.lastTick = Date.now();
	};

	private tick() {
		const now = Date.now();
		// Timers are throttled or frozen in the background and during sleep; never credit a gap.
		const dt = Math.min(now - this.lastTick, 2000) / 1000;
		this.lastTick = now;
		if (document.visibilityState !== 'visible' || now - this.lastActive > IDLE_MS) return;
		if (localDay() !== this.day) {
			// Past midnight: what follows belongs to the new day.
			this.flush();
			this.day = localDay();
			this.id = null;
			this.seconds = this.saved = 0;
		}
		this.seconds += dt;
		if (!this.id && this.seconds >= START_AFTER_S) this.id = this.create();
		if (this.seconds - this.saved >= SAVE_EVERY_S) this.flush();
	}

	private async create(): Promise<number | null> {
		try {
			const res = await fetch(`/api/books/${this.bookId}/sessions`, {
				method: 'POST',
				keepalive: true
			});
			return res.ok ? ((await res.json()) as { id: number }).id : null;
		} catch {
			return null;
		}
	}

	private flush = () => {
		const pending = this.id;
		const total = Math.floor(this.seconds);
		if (!pending || total <= this.saved) return;
		this.saved = total;
		void pending.then(async (id) => {
			if (id === null) {
				if (this.id === pending) this.id = null; // creating it failed: try again later
				this.saved = 0;
				return;
			}
			try {
				const res = await fetch(`/api/books/${this.bookId}/sessions/${id}`, {
					method: 'PUT',
					keepalive: true,
					headers: { 'Content-Type': 'application/json' },
					body: JSON.stringify({ seconds: total })
				});
				if (!res.ok) throw new Error(String(res.status));
			} catch {
				this.saved = Math.min(this.saved, total - 1); // the next flush sends it again
			}
		});
	};

	stop() {
		if (!this.interval) return;
		clearInterval(this.interval);
		this.interval = null;
		for (const e of ['keydown', 'pointerdown', 'wheel', 'touchstart'])
			window.removeEventListener(e, this.active, { capture: true });
		document.removeEventListener('visibilitychange', this.visibility);
		window.removeEventListener('pagehide', this.flush);
		this.flush();
	}
}
