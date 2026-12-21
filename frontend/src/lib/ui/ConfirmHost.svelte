<script lang="ts">
	import { dialogs } from './overlays.svelte.js';
	import TriangleAlert from '@lucide/svelte/icons/triangle-alert';

	let el = $state<HTMLDialogElement>();
	let text = $state('');
	let field = $state<HTMLTextAreaElement>();
	let confirmBtn = $state<HTMLButtonElement>();
	const c = $derived(dialogs.current);

	$effect(() => {
		if (!el) return;
		if (c && !el.open) {
			text = c.kind === 'prompt' ? (c.value ?? '') : '';
			el.showModal();
			// The text box for a prompt; otherwise the safe choice, so Enter doesn't delete by accident.
			queueMicrotask(() => (c.kind === 'prompt' ? field?.focus() : el?.querySelector<HTMLButtonElement>('.cancel')?.focus()));
		} else if (!c && el.open) el.close();
	});

	function finish(ok: boolean) {
		const cur = dialogs.current;
		if (!cur) return;
		dialogs.current = null;
		if (cur.kind === 'ask') cur.resolve(ok);
		else cur.resolve(ok ? text.trim() : null);
	}

	function submit(e: SubmitEvent) {
		e.preventDefault();
		if (c?.kind === 'prompt' && !c.optional && !text.trim()) return;
		finish(true);
	}
</script>

<dialog
	bind:this={el}
	class="confirm"
	aria-labelledby="confirm-title"
	aria-describedby={c?.body ? 'confirm-body' : undefined}
	onclose={() => finish(false)}
	onclick={(e) => {
		if (e.target === el) finish(false);
	}}
>
	{#if c}
		<form onsubmit={submit}>
			<div class="head">
				{#if c.danger}<span class="warn" aria-hidden="true"><TriangleAlert size={20} /></span>{/if}
				<div class="min-w-0">
					<h2 id="confirm-title">{c.title}</h2>
					{#if c.body}<p id="confirm-body">{c.body}</p>{/if}
				</div>
			</div>
			{#if c.kind === 'prompt'}
				<label class="field">
					{c.label}
					<textarea
						bind:this={field}
						bind:value={text}
						rows="3"
						placeholder={c.placeholder}
						maxlength={c.maxlength ?? 2000}
						onkeydown={(e) => {
							if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) confirmBtn?.click();
						}}
					></textarea>
				</label>
			{/if}
			<div class="actions">
				<button type="button" class="btn ghost cancel" onclick={() => finish(false)}>{c.cancel ?? 'Cancel'}</button>
				<button
					bind:this={confirmBtn}
					class="btn"
					class:destructive={c.danger}
					disabled={c.kind === 'prompt' && !c.optional && !text.trim()}
				>
					{c.confirm ?? 'Confirm'}
				</button>
			</div>
		</form>
	{/if}
</dialog>

<style>
	.confirm {
		margin: auto;
		padding: 0;
		width: min(28rem, calc(100% - 2rem));
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		background: var(--surface);
		color: var(--ink);
		box-shadow: var(--shadow-3);
	}
	.confirm[open] {
		animation: pop 0.16s ease-out;
	}
	.confirm::backdrop {
		background: rgb(20 18 15 / 0.4);
		animation: fade 0.16s;
	}
	form {
		display: grid;
		gap: var(--space-16);
		padding: var(--space-24);
	}
	.head {
		display: flex;
		gap: var(--space-14);
		align-items: start;
	}
	.warn {
		flex: none;
		display: grid;
		place-items: center;
		width: 2.4rem;
		height: 2.4rem;
		border-radius: 50%;
		background: color-mix(in srgb, var(--danger) 12%, transparent);
		color: var(--danger);
	}
	h2 {
		margin: var(--space-2) 0 0;
		font-family: var(--serif);
		font-size: var(--text-18);
		line-height: 1.3;
	}
	p {
		margin: var(--space-6) 0 0;
		color: var(--muted);
		line-height: 1.5;
	}
	textarea {
		resize: vertical;
		min-height: 5rem;
	}
	.actions {
		display: flex;
		justify-content: flex-end;
		gap: var(--space-8);
	}
	@media (max-width: 480px) {
		.actions {
			flex-direction: column-reverse;
		}
		.confirm {
			margin-bottom: var(--space-16);
		}
	}
	@keyframes pop {
		from {
			opacity: 0;
			scale: 0.96;
		}
	}
	@keyframes fade {
		from {
			opacity: 0;
		}
	}
</style>
