import type { Position } from './types.js';

export interface RemoteProgress {
	locator?: string | null;
	percent: number;
	/** Goes up with every save on the server; absent before the first. */
	revision?: number | null;
	updated_at?: string | null;
}

export interface OtherDevice {
	locator: string;
	percent: number;
	revision: number | null;
	updated_at: string | null;
}

interface Stored {
	locator: string;
	percent: number;
	/** The server's revision the last time this device synced. */
	revision: number | null;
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
 * Decide where to open. Compares the server's revision with the one this device last saw, so no
 * clock is involved.
 */
export function decideStart(local: Stored | null, remote: RemoteProgress | null): StartDecision {
	if (!remote?.locator) return { start: local?.locator ?? null, otherDevice: null };
	if (!local) return { start: remote.locator, otherDevice: null };
	if (local.locator === remote.locator) return { start: local.locator, otherDevice: null };

	const serverChangedElsewhere = local.revision !== (remote.revision ?? null);
	const farApart = Math.abs(remote.percent - local.percent) >= PROMPT_THRESHOLD;
	if (serverChangedElsewhere && farApart) {
		return {
			start: local.locator,
			otherDevice: {
				locator: remote.locator,
				percent: remote.percent,
				revision: remote.revision ?? null,
				updated_at: remote.updated_at ?? null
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
 * Every save names the server revision this device last saw (`base`). If another device has
 * saved since, the server answers 409 with the position found there; saving then pauses and
 * `onConflict` fires, so a stale device (an idle tab, an offline phone) can never silently
 * overwrite a further position. The user's choice resolves it: `adopt` or `overwrite`.
 */
export class ProgressSync {
	/** Called when another device has saved a position this device hasn't seen. */
	onConflict: (other: OtherDevice) => void = () => {};

	/** Called with true when a save finds the reader signed out, and with false when one works. */
	onSignedOut: (out: boolean) => void = () => {};

	private latest: Position | null = null;
	private sentKey: string | null = null;
	private base: number | null = null;
	private blocked = false;
	private timer: ReturnType<typeof setTimeout> | null = null;
	private inflight: Promise<void> | null = null;
	private destroyed = false;
	private url: string;
	private storeKey: string;

	/** The place kept on this device is the reader's own: a browser may be shared. */
	constructor(userId: string, bookId: string) {
		this.url = `/api/books/${bookId}/progress`;
		this.storeKey = `fbooks.pos.${userId}.${bookId}`;
	}

	local(): Stored | null {
		try {
			const v = JSON.parse(localStorage.getItem(this.storeKey) ?? 'null');
			return v && typeof v.locator === 'string' ? v : null;
		} catch {
			return null;
		}
	}

	/** Fetch the server's position, and remember its revision as the base for later saves. */
	async remote(): Promise<RemoteProgress | null> {
		try {
			const r = await fetch(this.url);
			if (!r.ok) return null;
			const remote: RemoteProgress = await r.json();
			this.base = remote.revision ?? null;
			return remote;
		} catch {
			return null; // offline: read from the local position
		}
	}

	private store(pos: Position, revision: number | null) {
		try {
			localStorage.setItem(
				this.storeKey,
				JSON.stringify({ locator: pos.locator, percent: pos.percent, revision } satisfies Stored)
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
		this.store(pos, this.local()?.revision ?? null);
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
		this.base = other.revision;
		this.blocked = false;
		this.sentKey = null;
		this.latest = null; // where we were before the jump must not be saved over it
		this.store({ locator: other.locator, percent: other.percent, label: '' }, other.revision);
	}

	/** The user chose to stay where they are: this device's position replaces the other one. */
	overwrite(other: OtherDevice) {
		this.base = other.revision;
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
				body: JSON.stringify({
					locator: pos.locator,
					percent: pos.percent,
					base_revision: this.base
				}),
				keepalive
			});
			if (res.status === 409) {
				const cur = (await res.json()).current as RemoteProgress | undefined;
				this.blocked = true;
				if (cur?.locator && !this.destroyed) {
					this.onConflict({
						locator: cur.locator,
						percent: cur.percent,
						revision: cur.revision ?? null,
						updated_at: cur.updated_at ?? null
					});
				}
				return;
			}
			// The book is gone, or this account may no longer read it: asking again won't help.
			if (res.status === 404 || res.status === 403) {
				this.blocked = true;
				return;
			}
			if (res.status === 401 && !this.destroyed) this.onSignedOut(true);
			if (!res.ok) throw new Error(String(res.status));
			this.onSignedOut(false);
			this.sentKey = this.key(pos);
			// Also for keepalive saves: a tab that was only hidden comes back and saves again.
			const saved: RemoteProgress = await res.json();
			this.base = saved.revision ?? null;
			this.store(this.latest ?? pos, this.base);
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
