<script lang="ts">
	import { toasts } from './overlays.svelte.js';
	import X from '@lucide/svelte/icons/x';
	import CircleCheck from '@lucide/svelte/icons/circle-check';
	import CircleAlert from '@lucide/svelte/icons/circle-alert';
</script>

<!-- One live region for every toast, so screen readers hear each message once. -->
<div class="toaster" aria-live="polite" aria-atomic="false">
	{#each toasts.list as t (t.id)}
		<div class="toast" class:error={t.tone === 'error'}>
			{#if t.tone === 'error'}<CircleAlert size={18} />{:else}<CircleCheck size={18} />{/if}
			<span class="msg">{t.message}</span>
			{#if t.action}
				<button
					class="action"
					onclick={() => {
						t.action?.run();
						toasts.dismiss(t.id);
					}}>{t.action.label}</button
				>
			{/if}
			<button class="close" onclick={() => toasts.dismiss(t.id)} aria-label="Dismiss"><X size={15} /></button>
		</div>
	{/each}
</div>

<style>
	.toaster {
		position: fixed;
		z-index: 60;
		left: 50%;
		bottom: calc(5.25rem + env(safe-area-inset-bottom));
		translate: -50% 0;
		display: grid;
		gap: var(--space-8);
		width: min(26rem, calc(100% - 1.5rem));
		pointer-events: none;
	}
	@media (min-width: 900px) {
		.toaster {
			left: auto;
			right: 1.5rem;
			bottom: 1.5rem;
			translate: none;
		}
	}
	.toast {
		pointer-events: auto;
		display: flex;
		align-items: center;
		gap: var(--space-10);
		padding: var(--space-8) var(--space-8) var(--space-8) var(--space-14);
		border-radius: var(--radius-lg);
		background: var(--ink);
		color: var(--bg);
		font-size: var(--text-14);
		box-shadow: var(--shadow-3);
		animation: rise 0.22s cubic-bezier(0.2, 0.8, 0.2, 1);
	}
	.toast > :global(svg) {
		flex: none;
		color: color-mix(in srgb, var(--accent) 55%, var(--bg));
	}
	.toast.error > :global(svg) {
		color: var(--danger);
	}
	.msg {
		flex: 1;
		min-width: 0;
		line-height: 1.35;
	}
	.action {
		flex: none;
		border: 0;
		background: color-mix(in srgb, var(--bg) 14%, transparent);
		color: inherit;
		font-weight: 600;
		font-size: var(--text-14);
		padding: var(--space-6) var(--space-12);
		border-radius: var(--radius-sm);
		cursor: pointer;
	}
	.action:hover {
		background: color-mix(in srgb, var(--bg) 24%, transparent);
	}
	.close {
		flex: none;
		display: grid;
		place-items: center;
		width: 28px;
		height: 28px;
		border: 0;
		border-radius: var(--radius-sm);
		background: transparent;
		color: inherit;
		opacity: 0.6;
		cursor: pointer;
	}
	.close:hover {
		opacity: 1;
	}
	@keyframes rise {
		from {
			opacity: 0;
			translate: 0 0.6rem;
			scale: 0.98;
		}
	}
</style>
