<script lang="ts">
	// Progress for uploads started outside the Upload page (drag and drop on the library).
	import { uploads } from '#lib/upload.svelte.js';
	import Check from '@lucide/svelte/icons/check';
	import LoaderCircle from '@lucide/svelte/icons/loader-circle';
	import CircleAlert from '@lucide/svelte/icons/circle-alert';
	import X from '@lucide/svelte/icons/x';

	const items = $derived(uploads.items.filter((i) => i.status !== 'canceled'));
	const busy = $derived(uploads.pending.length);
	const done = $derived(items.filter((i) => i.status === 'done').length);
	const errors = $derived(items.filter((i) => i.status === 'error'));
	const overall = $derived.by(() => {
		if (!items.length) return 0;
		const sum = items.reduce((n, i) => n + (i.status === 'uploading' ? i.progress : i.status === 'queued' ? 0 : 1), 0);
		return sum / items.length;
	});

	// Finished batches with nothing to report tidy themselves away.
	$effect(() => {
		if (busy || errors.length || !items.length) return;
		const t = setTimeout(() => uploads.clearFinished(), 4000);
		return () => clearTimeout(t);
	});
</script>

{#if items.length}
	<div class="tray" role="status" aria-live="polite">
		<div class="flex items-center gap-2.5">
			{#if busy}
				<LoaderCircle size={18} class="animate-spin text-accent" />
				<span class="flex-1 text-sm font-medium">Adding {busy} {busy === 1 ? 'book' : 'books'}…</span>
			{:else}
				<Check size={18} class="text-ok" />
				<span class="flex-1 text-sm font-medium">
					{done} {done === 1 ? 'book' : 'books'} added{#if errors.length}, {errors.length} failed{/if}
				</span>
				<button class="icon-btn -my-1 -mr-1 !h-8 !w-8" onclick={() => uploads.clearFinished()} aria-label="Dismiss">
					<X size={16} />
				</button>
			{/if}
		</div>
		{#if busy}
			<div class="bar"><span style="width:{Math.round(overall * 100)}%"></span></div>
		{/if}
		{#if errors.length}
			<ul class="mt-2 grid gap-1.5 text-sm">
				{#each errors as e (e)}
					<li class="flex gap-2">
						<CircleAlert size={16} class="mt-0.5 shrink-0 text-danger" />
						<span class="min-w-0"><span class="block truncate font-medium">{e.file.name}</span><span class="muted">{e.message}</span></span>
					</li>
				{/each}
			</ul>
		{/if}
	</div>
{/if}

<style>
	.tray {
		position: fixed;
		z-index: 30;
		right: 1rem;
		bottom: calc(4.75rem + env(safe-area-inset-bottom));
		width: min(22rem, 100% - 2rem);
		padding: var(--space-12) var(--space-16);
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		background: var(--surface);
		box-shadow: var(--shadow-3);
		animation: rise 0.2s ease-out;
	}
	@media (min-width: 900px) {
		.tray {
			bottom: 1.25rem;
			right: 1.25rem;
		}
	}
	.bar {
		height: 4px;
		margin-top: var(--space-10);
		border-radius: 999px;
		background: var(--sunken);
		overflow: hidden;
	}
	.bar span {
		display: block;
		height: 100%;
		background: var(--accent);
		transition: width 0.2s ease;
	}
	@keyframes rise {
		from {
			opacity: 0;
			transform: translateY(8px);
		}
	}
</style>
