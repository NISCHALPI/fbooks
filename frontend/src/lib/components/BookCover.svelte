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
	// A bound book fills that box and has a spine. Papers, notes and other loose pages stand at the
	// bottom of it in their own shape, whole.
	import { isBound, type DocumentType } from '#lib/documentTypes.js';

	let {
		id,
		title,
		author = null,
		hasCover,
		format = '',
		type = null,
		progress = null,
		eager = false
	}: {
		id: string;
		title: string;
		author?: string | null;
		hasCover: boolean;
		format?: string;
		type?: DocumentType | null;
		progress?: number | null;
		eager?: boolean;
	} = $props();

	let failed = $state(false);
	let loaded = $state(false);
	let img = $state<HTMLImageElement>();
	// Width by height of a loose page. A4 until the picture says otherwise.
	let shape = $state(1 / Math.SQRT2);
	function onload() {
		loaded = true;
		if (img?.naturalHeight) shape = Math.max(2 / 3, img.naturalWidth / img.naturalHeight);
	}
	// A cached image can finish before the load handler is attached.
	$effect(() => {
		if (img?.complete && img.naturalWidth) onload();
	});

	const loose = $derived(!isBound(type));
	const hue = $derived(coverHue(title));
	const pct = $derived(progress == null ? null : Math.max(0, Math.min(100, Math.round(progress))));
</script>

<div class="stand">
	<div class="cover" class:loose class:loaded={loaded || !hasCover || failed} style:--h={hue} style:--shape={shape}>
		{#if hasCover && !failed}
			<img
				bind:this={img}
				src="/api/books/{id}/cover"
				alt=""
				loading={eager ? 'eager' : 'lazy'}
				decoding="async"
				{onload}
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
</div>

<style>
	.stand {
		display: flex;
		align-items: flex-end;
		aspect-ratio: 2 / 3;
	}
	.cover {
		position: relative;
		width: 100%;
		height: 100%;
		border-radius: 3px 6px 6px 3px;
		overflow: hidden;
		background: hsl(var(--h) 14% 60% / 0.3);
		box-shadow: var(--cover-shadow);
		isolation: isolate;
		transition: box-shadow 0.2s;
	}
	/* A hairline edge, so a white first page still reads as a book on a light background. */
	.cover::before {
		content: '';
		position: absolute;
		inset: 0;
		z-index: 1;
		border-radius: inherit;
		box-shadow: inset 0 0 0 1px light-dark(rgb(0 0 0 / 0.1), rgb(255 255 255 / 0.07));
		pointer-events: none;
	}
	/* The spine. */
	.cover::after {
		content: '';
		position: absolute;
		inset: 0 auto 0 0;
		width: 6px;
		background: linear-gradient(90deg, rgb(0 0 0 / 0.14), rgb(255 255 255 / 0.08) 60%, transparent);
		pointer-events: none;
	}
	.loose {
		height: auto;
		aspect-ratio: var(--shape);
		border-radius: 1px;
		background: light-dark(#fff, #2a2723);
	}
	/* White pages are softened a little on a dark screen. */
	.loose::before {
		background: light-dark(transparent, rgb(20 19 17 / 0.12));
	}
	.loose::after {
		content: none;
	}
	img {
		width: 100%;
		height: 100%;
		object-fit: cover;
		opacity: 0;
		transition: opacity 0.15s;
	}
	.loaded img {
		opacity: 1;
	}
	.loose .plain {
		background: light-dark(#fff, #e9e6df);
		color: #2b2925;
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
</style>
