<script lang="ts">
	// The fbooks mark: a lowercase f on a green cover whose stem runs out as a brass bookmark.
	let { wordmark = true }: { wordmark?: boolean } = $props();
</script>

<span class="logo">
	<svg viewBox="0 0 64 64" aria-hidden="true">
		<rect x="5" y="3" width="54" height="50" rx="12" fill="var(--accent)" />
		<path d="M29 41V24.5C29 15.5 33.5 11.5 42 11.5" fill="none" stroke="var(--accent-ink)" stroke-width="8" stroke-linecap="round" />
		<path d="M19.5 27H39" stroke="var(--accent-ink)" stroke-width="7" stroke-linecap="round" />
		<path d="M25 40H33V61L29 56.5L25 61Z" fill="var(--brass)" />
	</svg>
	{#if wordmark}<span class="brand-mark">fbooks</span>{/if}
</span>

<style>
	.logo {
		display: inline-flex;
		align-items: center;
		gap: 0.4em;
		line-height: 1;
	}
	svg {
		width: 1.35em;
		height: 1.35em;
		flex: none;
		/* The ribbon hangs below the cover; nudge it so the cover sits on the text's x-height. */
		translate: 0 0.12em;
	}
</style>
