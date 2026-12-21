<script lang="ts">
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import { formatBytes } from '#lib/errors.js';
	import { uploads as queue } from '#lib/upload.svelte.js';
	import FileUp from '@lucide/svelte/icons/file-up';
	import FileText from '@lucide/svelte/icons/file-text';
	import Check from '@lucide/svelte/icons/check';
	import X from '@lucide/svelte/icons/x';
	let dragging = $state(false);
	let input: HTMLInputElement;

	// How much of the upload limit is used, kept up as books are added.
	let room = $state.raw<components['schemas']['MyStorage'] | null>(null);
	$effect(() => {
		void queue.added;
		void server
			.GET('/api/storage')
			.then((r) => (room = r.data ?? null))
			.catch(() => {});
	});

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

<div class="mx-auto max-w-2xl">
<h1>Upload books</h1>
<p class="muted">PDF and EPUB. Only you can open what you upload; admins can see the titles.</p>
{#if room}
	<p class="muted text-sm" data-testid="storage">
		You’ve used {formatBytes(room.used_bytes)} of {formatBytes(room.limit_bytes)}. One file can be up to {formatBytes(room.max_file_bytes)}.
	</p>
{/if}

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
	<div class="drop-icon"><FileUp size={28} strokeWidth={1.6} /></div>
	<p class="font-medium text-ink">Drag files here</p>
	<p class="muted mb-2 text-sm">or</p>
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
			<li class="row" data-status={item.status}>
				<span class="file-icon" aria-hidden="true">
					{#if item.status === 'done'}<Check size={18} strokeWidth={2.5} />{:else if item.status === 'error'}<X size={18} strokeWidth={2.5} />{:else}<FileText size={18} />{/if}
				</span>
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
</div>

<style>
	.drop {
		display: grid;
		justify-items: center;
		padding: 2.75rem var(--space-16);
		margin: var(--space-24) 0;
		border: 1.5px dashed var(--border-strong);
		border-radius: var(--radius-xl);
		background: var(--surface);
		text-align: center;
		transition:
			border-color 0.15s,
			background-color 0.15s;
	}
	.drop.dragging {
		border-color: var(--accent);
		background: var(--accent-soft);
	}
	.drop p {
		margin: 0;
	}
	.drop-icon {
		display: grid;
		place-items: center;
		width: 56px;
		height: 56px;
		margin-bottom: var(--space-14);
		border-radius: var(--radius-lg);
		background: var(--accent-soft);
		color: var(--accent);
	}
	.list {
		list-style: none;
		padding: 0;
		margin: 0 0 var(--space-16);
		border: 1px solid var(--border);
		border-radius: var(--radius-lg);
		background: var(--surface);
		overflow: hidden;
	}
	.row {
		display: flex;
		gap: var(--space-12) var(--space-16);
		align-items: center;
		flex-wrap: wrap;
		padding: var(--space-12) var(--space-16);
	}
	.row + .row {
		border-top: 1px solid var(--border);
	}
	.file-icon {
		display: grid;
		place-items: center;
		flex: none;
		width: 36px;
		height: 36px;
		border-radius: var(--radius);
		background: var(--sunken);
		color: var(--muted);
	}
	[data-status='done'] .file-icon {
		background: color-mix(in srgb, var(--ok) 14%, transparent);
		color: var(--ok);
	}
	[data-status='error'] .file-icon {
		background: color-mix(in srgb, var(--danger) 12%, transparent);
		color: var(--danger);
	}
	.info {
		display: grid;
		flex: 1;
		min-width: 0;
	}
	.name {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-weight: 500;
	}
	.state {
		display: flex;
		align-items: center;
		gap: var(--space-12);
		font-size: var(--text-14);
	}
	.small {
		font-size: var(--text-13);
	}
	progress {
		width: 8rem;
		height: 6px;
		appearance: none;
		border: 0;
		border-radius: 999px;
		background: var(--sunken);
		overflow: hidden;
	}
	progress::-webkit-progress-bar {
		background: var(--sunken);
	}
	progress::-webkit-progress-value {
		background: var(--accent);
		border-radius: 999px;
		transition: width 0.2s;
	}
	progress::-moz-progress-bar {
		background: var(--accent);
		border-radius: 999px;
	}
	.ok {
		color: var(--ok);
		font-weight: 600;
	}
	.bad {
		color: var(--danger);
	}
	.tiny {
		min-height: 30px;
		padding: var(--space-2) var(--space-12);
		font-size: var(--text-14);
	}
	.actions {
		display: flex;
		gap: var(--space-12);
		flex-wrap: wrap;
	}
</style>
