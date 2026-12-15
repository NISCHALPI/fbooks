<script lang="ts">
	import { formatBytes } from '#lib/errors.js';
	import { UploadQueue } from '#lib/upload.svelte.js';

	const queue = new UploadQueue();
	let dragging = $state(false);
	let input: HTMLInputElement;

	const anyDone = $derived(queue.items.some((i) => i.status === 'done'));
	const anyFinished = $derived(queue.items.some((i) => i.status !== 'queued' && i.status !== 'uploading'));

	function onPick() {
		if (input.files) queue.add(Array.from(input.files));
		input.value = ''; // allow picking the same file again after a failure
	}
	function onDrop(e: DragEvent) {
		e.preventDefault();
		dragging = false;
		if (e.dataTransfer?.files) queue.add(Array.from(e.dataTransfer.files));
	}
</script>

<svelte:head><title>Upload · fbooks</title></svelte:head>

<h1>Upload books</h1>
<p class="muted">PDF and EPUB. Uploads are private to you until you choose to share one.</p>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
	class="drop"
	class:dragging
	ondragover={(e) => {
		e.preventDefault();
		dragging = true;
	}}
	ondragleave={() => (dragging = false)}
	ondrop={onDrop}
>
	<p><strong>Drag files here</strong> or</p>
	<button class="btn" onclick={() => input.click()}>Choose files</button>
	<input
		bind:this={input}
		class="sr-only"
		type="file"
		multiple
		accept=".pdf,.epub,application/pdf,application/epub+zip"
		onchange={onPick}
		aria-label="Choose PDF or EPUB files to upload"
		tabindex="-1"
	/>
</div>

{#if queue.items.length}
	<ul class="list" aria-live="polite">
		{#each queue.items as item (item)}
			<li class="card row" data-status={item.status}>
				<div class="info">
					<span class="name">{item.file.name}</span>
					<span class="muted small">{formatBytes(item.file.size)}</span>
				</div>
				<div class="state">
					{#if item.status === 'uploading' || item.status === 'queued'}
						<progress max="1" value={item.progress} aria-label="Upload progress for {item.file.name}"></progress>
						<span class="muted small">{item.status === 'queued' ? 'Waiting…' : `${Math.round(item.progress * 100)}%`}</span>
						<button class="btn secondary tiny" onclick={() => queue.cancel(item)}>Cancel</button>
					{:else if item.status === 'done'}
						<span class="ok">Added</span>
						<a href="/read/{item.bookId}">Open</a>
					{:else if item.status === 'canceled'}
						<span class="muted">Canceled</span>
						<button class="btn secondary tiny" onclick={() => queue.retry(item)}>Retry</button>
					{:else}
						<span class="bad" role="alert">{item.message}</span>
						{#if !item.message.startsWith('Only PDF') && !item.message.startsWith('Not a PDF') && !item.message.startsWith('Already')}
							<button class="btn secondary tiny" onclick={() => queue.retry(item)}>Retry</button>
						{/if}
					{/if}
				</div>
			</li>
		{/each}
	</ul>
	<div class="actions">
		{#if anyDone}<a class="btn" href="/library">Go to library</a>{/if}
		{#if anyFinished}<button class="btn secondary" onclick={() => queue.clearFinished()}>Clear finished</button>{/if}
	</div>
{/if}

<style>
	.drop {
		display: grid;
		justify-items: center;
		gap: 0.5rem;
		padding: 2.5rem 1rem;
		margin: 1.25rem 0;
		border: 2px dashed var(--border);
		border-radius: var(--radius);
		background: var(--surface);
		text-align: center;
	}
	.drop.dragging {
		border-color: var(--accent);
		background: color-mix(in srgb, var(--accent) 8%, var(--surface));
	}
	.drop p {
		margin: 0;
	}
	.list {
		list-style: none;
		padding: 0;
		margin: 0 0 1rem;
		display: grid;
		gap: 0.6rem;
	}
	.row {
		display: flex;
		gap: 1rem;
		align-items: center;
		justify-content: space-between;
		flex-wrap: wrap;
		padding: 0.75rem 1rem;
	}
	.info {
		display: grid;
		min-width: 0;
	}
	.name {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		max-width: 38ch;
	}
	.state {
		display: flex;
		align-items: center;
		gap: 0.75rem;
	}
	.small {
		font-size: 0.85rem;
	}
	progress {
		width: 9rem;
		accent-color: var(--accent);
	}
	.ok {
		color: var(--ok);
		font-weight: 600;
	}
	.bad {
		color: var(--danger);
	}
	.tiny {
		min-height: 32px;
		padding: 0.15rem 0.7rem;
		font-size: 0.85rem;
	}
	.actions {
		display: flex;
		gap: 0.75rem;
		flex-wrap: wrap;
	}
</style>
