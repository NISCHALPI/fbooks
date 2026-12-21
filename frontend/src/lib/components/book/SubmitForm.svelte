<script lang="ts">
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import DetailsFields from '#lib/components/book/DetailsFields.svelte';
	import TagPicker from '#lib/components/TagPicker.svelte';
	import Select from '#lib/ui/Select.svelte';
	import { problem } from '#lib/catalog.js';
	import { fromForm, toForm } from '#lib/details.js';
	import { label, loadTags, type Tag } from '#lib/tags.js';
	import { onMount, untrack } from 'svelte';

	type Book = components['schemas']['Book'];
	type Found = components['schemas']['Found'];

	let { book, onsent, oncancel }: { book: Book; onsent: () => void; oncancel: () => void } =
		$props();

	// Filled in from your book, for you to check and fix (#5).
	let form = $state(untrack(() => toForm(book)));
	let tags = $state.raw<Tag[]>([]);
	let picked = $state.raw<string[]>([]);
	let newTag = $state('');
	let newTagParent = $state('');
	let mayShare = $state(false);
	let error = $state('');
	let busy = $state(false);

	let found = $state.raw<Found[] | null>(null);
	let looking = $state(false);
	let lookupError = $state('');

	onMount(() => {
		loadTags('catalog')
			.then((t) => (tags = t))
			.catch(() => (error = 'Couldn’t load the catalog’s tags. Reload the page.'));
	});

	async function lookup() {
		looking = true;
		lookupError = '';
		found = null;
		const res = await server
			.POST('/api/book-details/lookup', {
				body: { isbn: form.isbn.trim() || null, title: form.title.trim() || null }
			})
			.catch(() => null);
		if (res?.data) found = res.data.results;
		else lookupError = problem(res?.error);
		looking = false;
	}

	/** Takes what was found, keeping what it has nothing to say about. */
	function use(f: Found) {
		form = {
			...form,
			title: f.title,
			author: f.author ?? form.author,
			publisher: f.publisher ?? form.publisher,
			year: f.published_year?.toString() ?? form.year,
			isbn: f.isbn ?? form.isbn,
			language: f.language ?? form.language
		};
		found = null;
	}

	async function submit(e: SubmitEvent) {
		e.preventDefault();
		if (busy) return;
		const details = fromForm(form);
		if (!details) return void (error = 'The year must be between 0 and 2999.');
		if (!picked.length && !newTag.trim()) return void (error = 'Pick at least one tag, or suggest one.');
		busy = true;
		error = '';
		const res = await server
			.POST('/api/books/{id}/submit', {
				params: { path: { id: book.id } },
				body: {
					details,
					tag_ids: picked,
					suggested_tag: newTag.trim() ? { name: newTag, parent_id: newTagParent || null } : null,
					may_share: mayShare
				}
			})
			.catch(() => null);
		busy = false;
		if (res?.data) onsent();
		else error = problem(res?.error);
	}
</script>

<form class="card" onsubmit={submit} aria-label="Submit to the catalog">
	<p class="muted text-sm">
		A copy goes to the catalog for every member to read, once an admin accepts it. Check the details:
		they’re what others will see.
	</p>

	<DetailsFields bind:form authorRequired />

	<div class="lookup">
		<button type="button" class="btn secondary" disabled={looking} onclick={lookup}>
			{looking ? 'Looking…' : 'Fetch details'}
		</button>
		<span class="muted text-sm">Sends only the ISBN, or else the title, to Open Library and Crossref.</span>
	</div>
	{#if lookupError}<p class="alert" role="alert">{lookupError}</p>{/if}
	{#if found}
		<ul class="found" aria-label="Details found">
			{#each found as f, i (i)}
				<li>
					<div class="min-w-0">
						<strong>{f.title}</strong>
						<div class="muted text-sm">
							{[f.author, f.publisher, f.published_year, f.isbn].filter(Boolean).join(' · ')}
						</div>
					</div>
					<button type="button" class="btn secondary" onclick={() => use(f)}>Use</button>
				</li>
			{:else}
				<li class="muted text-sm">Nothing found. Check the ISBN or title.</li>
			{/each}
		</ul>
	{/if}

	<fieldset>
		<legend>Tags</legend>
		<TagPicker {tags} value={picked} disabled={busy} onchange={(ids) => (picked = ids)} />
		<div class="pair">
			<label>Suggest a new tag <input bind:value={newTag} maxlength="100" placeholder="If none fits" /></label>
			<div class="under">
				<span aria-hidden="true">Under</span>
				<Select
					bind:value={newTagParent}
					options={[{ value: '', label: 'Top level' }, ...tags.map((t) => ({ value: t.id, label: label(tags, t.id) }))]}
					label="The new tag goes under"
					full
				/>
			</div>
		</div>
	</fieldset>

	<label class="tick">
		<input type="checkbox" bind:checked={mayShare} />
		I’m allowed to share this book
	</label>

	{#if error}<p class="alert" role="alert">{error}</p>{/if}
	<div class="actions">
		<button class="btn" disabled={busy || !mayShare}>Submit</button>
		<button type="button" class="btn secondary" onclick={oncancel}>Cancel</button>
	</div>
</form>

<style>
	form {
		display: grid;
		gap: var(--space-12);
		padding: var(--space-16);
	}
	p {
		margin: 0;
	}
	.lookup,
	.actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-8);
	}
	.found {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-6);
	}
	.found li {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-12);
		padding: var(--space-8) var(--space-12);
		border: 1px solid var(--border);
		border-radius: var(--radius);
	}
	fieldset {
		display: grid;
		gap: var(--space-10);
		min-width: 0;
		margin: 0;
		padding: 0;
		border: 0;
	}
	legend,
	label,
	.under {
		font-size: var(--text-14);
		font-weight: 500;
		color: var(--muted);
	}
	label,
	.under {
		display: grid;
		align-content: start;
		gap: var(--space-6);
		min-width: 0;
	}
	.tick {
		display: flex;
		align-items: center;
		gap: var(--space-8);
		color: var(--ink);
	}
	.tick input {
		width: 1.1rem;
		height: 1.1rem;
		flex: none;
	}
	.pair {
		display: grid;
		gap: var(--space-12);
		grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr));
	}
	.pair input {
		width: 100%;
		min-width: 0;
	}
</style>
