// App-wide confirm/prompt dialogs and toasts. The hosts (ConfirmHost, Toaster) are mounted once in
// the root layout; anything can call these without passing components around.

export type AskOptions = {
	title: string;
	body?: string;
	confirm?: string;
	cancel?: string;
	/** Paints the confirm button red: for deletes and other things that can't be taken back. */
	danger?: boolean;
};
export type PromptOptions = AskOptions & {
	label: string;
	placeholder?: string;
	/** Text the box starts with. */
	value?: string;
	maxlength?: number;
	/** The box may be left empty. */
	optional?: boolean;
};

type Open =
	| (AskOptions & { kind: 'ask'; resolve: (ok: boolean) => void })
	| (PromptOptions & { kind: 'prompt'; resolve: (text: string | null) => void });

class Dialogs {
	current = $state<Open | null>(null);

	/** Closes whatever is open as if it was cancelled. */
	dismiss() {
		const c = this.current;
		this.current = null;
		if (c?.kind === 'ask') c.resolve(false);
		else c?.resolve(null);
	}

	/** Resolves true when confirmed, false when cancelled or dismissed. */
	ask(o: AskOptions): Promise<boolean> {
		this.dismiss();
		return new Promise((resolve) => (this.current = { ...o, kind: 'ask', resolve }));
	}

	/** Resolves with the trimmed text, or null when cancelled. Empty text needs `optional`. */
	prompt(o: PromptOptions): Promise<string | null> {
		this.dismiss();
		return new Promise((resolve) => (this.current = { ...o, kind: 'prompt', resolve }));
	}
}
export const dialogs = new Dialogs();

export type Toast = {
	id: number;
	message: string;
	tone: 'neutral' | 'error';
	action?: { label: string; run: () => void };
};

class Toasts {
	list = $state<Toast[]>([]);
	private next = 1;

	show(
		message: string,
		o: { tone?: Toast['tone']; action?: Toast['action']; duration?: number } = {}
	): number {
		const id = this.next++;
		// Three at most; the oldest makes way.
		this.list = [...this.list.slice(-2), { id, message, tone: o.tone ?? 'neutral', action: o.action }];
		setTimeout(() => this.dismiss(id), o.duration ?? (o.action ? 6000 : 3500));
		return id;
	}

	error(message: string) {
		return this.show(message, { tone: 'error', duration: 6000 });
	}

	dismiss(id: number) {
		this.list = this.list.filter((t) => t.id !== id);
	}
}
export const toasts = new Toasts();
