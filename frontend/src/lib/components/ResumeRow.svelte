<script lang="ts">
	// The books someone is in the middle of, each a step from where they stopped.
	import type { components } from '#lib/api/server-schema.js';
	import BookCover from '#lib/components/BookCover.svelte';
	import ScrollRow from '#lib/ui/ScrollRow.svelte';

	let { books }: { books: components['schemas']['Book'][] } = $props();
</script>

<ScrollRow wide>
	{#each books as b (b.id)}
		{@const pct = Math.round(b.progress_percent ?? 0)}
		<li>
			<a href="/read/{b.id}" data-sveltekit-preload-code="hover">
				<span class="thumb"><BookCover id={b.id} title={b.title} hasCover={b.has_cover} type={b.document_type} eager /></span>
				<span class="text">
					<span class="title">{b.title}</span>
					<span class="author">{b.author ?? 'Unknown author'}</span>
					<span class="where">
						<span class="track" aria-hidden="true" data-testid="progress"><span style:width="{pct}%"></span></span>
						{pct}%<span class="sr-only"> read</span>
					</span>
				</span>
			</a>
		</li>
	{/each}
</ScrollRow>

<style>
	a {
		display: flex;
		gap: var(--space-14);
		height: 100%;
		padding: var(--space-12);
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		background: var(--surface);
		color: inherit;
		text-decoration: none;
		transition: border-color 0.15s;
	}
	a:hover {
		border-color: var(--border-strong);
	}
	a:hover .title {
		color: var(--accent);
	}
	.thumb {
		flex: none;
		width: 58px;
	}
	.text {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
	}
	.title {
		font-family: var(--serif);
		font-weight: 600;
		font-size: var(--text-15);
		line-height: 1.3;
		display: -webkit-box;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		-webkit-box-orient: vertical;
		overflow: hidden;
		overflow-wrap: anywhere;
	}
	.author {
		font-size: var(--text-13);
		color: var(--muted);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.where {
		display: flex;
		align-items: center;
		gap: var(--space-10);
		margin-top: auto;
		font-size: var(--text-13);
		color: var(--muted);
	}
	.track {
		flex: 1;
		height: 4px;
		border-radius: 999px;
		background: var(--border);
		overflow: hidden;
	}
	.track span {
		display: block;
		height: 100%;
		border-radius: inherit;
		background: var(--brass);
	}
</style>
