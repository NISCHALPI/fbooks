<script lang="ts" module>
	/** A stable, muted cloth colour per title: the hue of the stand-in cover. */
	export function coverHue(title: string): number {
		let h = 0;
		for (const ch of title) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
		return h % 360;
	}
</script>

<script lang="ts">
	// A book's cover, or a typeset stand-in for books without one. Fills its container's width at 2:3.
	let {
		id,
		title,
		author = null,
		hasCover,
		format = '',
		progress = null,
		eager = false
	}: {
		id: string;
		title: string;
		author?: string | null;
		hasCover: boolean;
		format?: string;
		progress?: number | null;
		eager?: boolean;
	} = $props();

	let failed = $state(false);
	let loaded = $state(false);
	let img = $state<HTMLImageElement>();
	// A cached image can finish before the load handler is attached.
	$effect(() => {
		if (img?.complete && img.naturalWidth) loaded = true;
	});

	const hue = $derived(coverHue(title));
	const pct = $derived(progress == null ? null : Math.max(0, Math.min(100, Math.round(progress))));
</script>

<div class="cover" class:loaded={loaded || !hasCover || failed} style="--h:{hue}">
	{#if hasCover && !failed}
		<img
			bind:this={img}
			src="/api/books/{id}/cover"
			alt=""
			loading={eager ? 'eager' : 'lazy'}
			decoding="async"
			onload={() => (loaded = true)}
			onerror={() => (failed = true)}
		/>
	{:else}
		<div class="plain" aria-hidden="true">
			<span class="t">{title}</span>
			{#if author}<span class="a">{author}</span>{/if}
			{#if format}<span class="f">{format.toUpperCase()}</span>{/if}
		</div>
	{/if}
	{#if pct}
		<span class="progress" aria-hidden="true" data-testid="progress"><span style="width:{pct}%"></span></span>
	{/if}
</div>

<style>
	.cover {
		position: relative;
		aspect-ratio: 2 / 3;
		border-radius: 4px 7px 7px 4px;
		overflow: hidden;
		background: var(--sunken);
		box-shadow: var(--cover-shadow);
		isolation: isolate;
	}
	/* A hairline edge, so a white first page still reads as a book on a light background. */
	.cover::before {
		content: '';
		position: absolute;
		inset: 0;
		z-index: 1;
		border-radius: inherit;
		box-shadow: inset 0 0 0 1px light-dark(rgb(0 0 0 / 0.08), rgb(255 255 255 / 0.07));
		pointer-events: none;
	}
	/* A hint of a spine on every cover. */
	.cover::after {
		content: '';
		position: absolute;
		inset: 0 auto 0 0;
		width: 6px;
		background: linear-gradient(90deg, rgb(0 0 0 / 0.14), rgb(255 255 255 / 0.08) 60%, transparent);
		pointer-events: none;
	}
	/* While a cover loads: a soft wash in the book's own colour, gently breathing. */
	.cover:not(.loaded) {
		background:
			radial-gradient(120% 80% at 30% 20%, hsl(var(--h) 30% 75% / 0.55), transparent 70%),
			hsl(var(--h) 18% 55% / 0.35);
		animation: pulse 1.2s ease-in-out infinite alternate;
	}
	img {
		width: 100%;
		height: 100%;
		object-fit: cover;
		opacity: 0;
		filter: blur(8px);
		scale: 1.04;
		transition:
			opacity 0.35s ease,
			filter 0.45s ease,
			scale 0.45s ease;
	}
	.loaded img {
		opacity: 1;
		filter: none;
		scale: 1;
	}
	.plain {
		height: 100%;
		display: flex;
		flex-direction: column;
		gap: 0.4em;
		padding: 14% 12% 10% 16%;
		background:
			linear-gradient(160deg, rgb(255 255 255 / 0.08), transparent 55%),
			hsl(var(--h) 22% 30%);
		color: hsl(var(--h) 30% 92%);
		container-type: inline-size;
	}
	.t {
		font-family: var(--serif);
		font-weight: 600;
		font-size: clamp(0.8rem, 11cqi, 1.5rem);
		line-height: 1.15;
		display: -webkit-box;
		-webkit-line-clamp: 5;
		line-clamp: 5;
		-webkit-box-orient: vertical;
		overflow: hidden;
		overflow-wrap: anywhere;
	}
	.a {
		font-size: clamp(0.6rem, 7cqi, 0.85rem);
		opacity: 0.75;
	}
	.f {
		margin-top: auto;
		font-size: clamp(0.55rem, 6cqi, 0.7rem);
		font-weight: 600;
		letter-spacing: 0.08em;
		opacity: 0.55;
	}
	.progress {
		position: absolute;
		inset: auto 0 0 0;
		z-index: 2;
		height: 4px;
		background: rgb(0 0 0 / 0.35);
	}
	.progress span {
		display: block;
		height: 100%;
		background: var(--brass);
	}
	@keyframes pulse {
		to {
			opacity: 0.6;
		}
	}
</style>
