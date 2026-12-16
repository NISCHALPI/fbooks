import type { Position } from './types.js';

export interface RemoteProgress {
	locator: string | null;
	percent: number;
	updated_at: string | null;
}

export interface OtherDevice {
	locator: string;
	percent: number;
	updated_at: string | null;
}

interface Stored {
	locator: string;
	percent: number;
	/** The server's updated_at the last time this device synced (its clock, never ours). */
	syncedAt: string | null;
}

export interface StartDecision {
	/** Where to open the book. */
	start: string | null;
	/** Set when the server holds a different, further position written by another device. */
	otherDevice: OtherDevice | null;
}

/** Another device only counts as "ahead" if it differs by at least this many percent. */
const PROMPT_THRESHOLD = 2;

/**
 * Decide where to open. Compares server timestamps with the one this device last saw instead
 * of comparing clocks, so a device with a wrong clock can't cause (or hide) the prompt.
 */
export function decideStart(local: Stored | null, remote: RemoteProgress | null): StartDecision {
	if (!remote?.locator) return { start: local?.locator ?? null, otherDevice: null };
	if (!local) return { start: remote.locator, otherDevice: null };
	if (local.locator === remote.locator) return { start: local.locator, otherDevice: null };

	const serverChangedElsewhere = local.syncedAt !== remote.updated_at;
	const farApart = Math.abs(remote.percent - local.percent) >= PROMPT_THRESHOLD;
	if (serverChangedElsewhere && farApart) {
		return {
			start: local.locator,
			otherDevice: {
				locator: remote.locator,
				percent: remote.percent,
				updated_at: remote.updated_at
			}
		};
	}
	return { start: local.locator, otherDevice: null };
}

const SAVE_DELAY_MS = 2000;
const RETRY_DELAY_MS = 10_000;

/**
 * Debounced, single-flight saving of the reading position.
 *
 * Every save names the server timestamp this device last saw (`base`). If another device has
 * saved since, the server answers 409 with the position found there; saving then pauses and
 * `onConflict` fires, so a stale device (an idle tab, an offline phone) can never silently
 * overwrite a further position. The user's choice resolves it: `adopt` or `overwrite`.
 */
export class ProgressSync {
	/** Called when another device has saved a position this device hasn't seen. */
	onConflict: (other: OtherDevice) => void = () => {};

	private latest: Position | null = null;
	private sentKey: string | null = null;
	private base: string | null = null;
	private blocked = false;
	private timer: ReturnType<typeof setTimeout> | null = null;
	private inflight: Promise<void> | null = null;
	private destroyed = false;
	private url: string;
	private storeKey: string;

	constructor(bookId: string) {
		this.url = `/api/books/${bookId}/progress`;
		this.storeKey = `fbooks.pos.${bookId}`;
	}

	local(): Stored | null {
		try {
			const v = JSON.parse(localStorage.getItem(this.storeKey) ?? 'null');
			return v && typeof v.locator === 'string' ? v : null;
		} catch {
			return null;
		}
	}

	/** Fetch the server's position, and remember its timestamp as the base for later saves. */
	async remote(): Promise<RemoteProgress | null> {
		try {
			const r = await fetch(this.url);
			if (!r.ok) return null;
			const remote: RemoteProgress = await r.json();
			this.base = remote.updated_at;
			return remote;
		} catch {
			return null; // offline: read from the local position
		}
	}

	private store(pos: Position, syncedAt: string | null) {
		try {
			localStorage.setItem(
				this.storeKey,
				JSON.stringify({ locator: pos.locator, percent: pos.percent, syncedAt } satisfies Stored)
			);
		} catch {
			/* ignore */
		}
	}

	private key(p: Position) {
		return `${p.locator}|${p.percent.toFixed(1)}`;
	}

	/** Called when the reader moves; cheap. */
	record(pos: Position) {
		this.latest = pos;
		this.store(pos, this.local()?.syncedAt ?? null);
		if (this.blocked) return;
		if (this.timer) clearTimeout(this.timer);
		this.timer = setTimeout(() => void this.flush(), SAVE_DELAY_MS);
	}

	/** Pause saving until the user has answered an "another device" prompt. */
	hold() {
		this.blocked = true;
	}

	/** The user chose the other device's position: save from it from now on. */
	adopt(other: OtherDevice) {
		this.base = other.updated_at;
		this.blocked = false;
		this.sentKey = null;
		this.latest = null; // where we were before the jump must not be saved over it
		this.store({ locator: other.locator, percent: other.percent, label: '' }, other.updated_at);
	}

	/** The user chose to stay where they are: this device's position replaces the other one. */
	overwrite(other: OtherDevice) {
		this.base = other.updated_at;
		this.blocked = false;
		this.sentKey = null;
		if (this.latest) void this.flush();
	}

	/**
	 * Send now. `keepalive` lets the request outlive the page (tab close / navigation). Saves are
	 * serialized: two in flight would carry the same `base`, and the second would conflict with
	 * the first.
	 */
	async flush(keepalive = false): Promise<void> {
		while (this.inflight) await this.inflight;
		if (this.timer) clearTimeout(this.timer);
		this.timer = null;
		const pos = this.latest;
		if (!pos || this.blocked || this.key(pos) === this.sentKey) return;
		this.inflight = this.send(pos, keepalive).finally(() => (this.inflight = null));
		await this.inflight;
	}

	private async send(pos: Position, keepalive: boolean) {
		try {
			const res = await fetch(this.url, {
				method: 'PUT',
				headers: { 'Content-Type': 'application/json' },
				body: JSON.stringify({ locator: pos.locator, percent: pos.percent, base: this.base }),
				keepalive
			});
			if (res.status === 409) {
				const cur = (await res.json()).detail?.current as RemoteProgress | undefined;
				this.blocked = true;
				if (cur?.locator && !this.destroyed) {
					this.onConflict({
						locator: cur.locator,
						percent: cur.percent,
						updated_at: cur.updated_at
					});
				}
				return;
			}
			if (!res.ok) throw new Error(String(res.status));
			this.sentKey = this.key(pos);
			// Also for keepalive saves: a tab that was only hidden comes back and saves again.
			const saved: RemoteProgress = await res.json();
			this.base = saved.updated_at;
			this.store(this.latest ?? pos, saved.updated_at);
		} catch {
			if (!this.destroyed) this.timer = setTimeout(() => void this.flush(), RETRY_DELAY_MS);
		}
	}

	destroy() {
		this.destroyed = true;
		void this.flush(true);
		if (this.timer) clearTimeout(this.timer);
	}
}
