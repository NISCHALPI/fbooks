import type { ReaderEngine, SearchHit } from './types.js';

const MAX_RESULTS = 200;
const DEBOUNCE_MS = 300;

/** State of the in-book search. It outlives the search sheet, so reopening shows the results. */
export class BookSearch {
	query = $state('');
	hits = $state.raw<SearchHit[]>([]);
	running = $state(false);
	capped = $state(false);
	private timer: ReturnType<typeof setTimeout> | null = null;
	private abort: AbortController | null = null;

	set(query: string, engine: ReaderEngine | null) {
		this.query = query;
		this.cancel();
		this.hits = [];
		this.capped = false;
		if (!engine || query.trim().length < 2) return;
		this.running = true;
		this.timer = setTimeout(() => void this.run(query, engine), DEBOUNCE_MS);
	}

	private async run(query: string, engine: ReaderEngine) {
		const abort = (this.abort = new AbortController());
		try {
			for await (const batch of engine.search(query, abort.signal)) {
				if (abort.signal.aborted) return;
				if (!batch.length) continue;
				const all = [...this.hits, ...batch];
				this.capped = all.length > MAX_RESULTS;
				this.hits = all.slice(0, MAX_RESULTS);
				if (this.capped) break;
			}
		} catch (e) {
			if (!abort.signal.aborted) console.warn('Search failed', e);
		}
		if (!abort.signal.aborted) this.running = false;
	}

	cancel() {
		if (this.timer) clearTimeout(this.timer);
		this.timer = null;
		this.abort?.abort();
		this.abort = null;
		this.running = false;
	}
}
