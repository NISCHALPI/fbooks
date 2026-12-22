<script lang="ts">
	import type { DetailsForm } from '#lib/details.js';

	import TypeSelect from '#lib/components/TypeSelect.svelte';

	let { form = $bindable(), authorRequired }: { form: DetailsForm; authorRequired: boolean } = $props();
</script>

<label>Title <input bind:value={form.title} required maxlength="500" /></label>
<label>Author <input bind:value={form.author} required={authorRequired} maxlength="500" /></label>
<label>Description <textarea bind:value={form.description} rows="5" maxlength="5000"></textarea></label>
<div class="pair">
	<div class="field">
		<span aria-hidden="true">Type</span>
		<TypeSelect value={form.document_type} onchange={(type) => (form.document_type = type)} full />
	</div>
	<label>Publisher <input bind:value={form.publisher} maxlength="200" /></label>
	<label>Year <input bind:value={form.year} inputmode="numeric" maxlength="4" /></label>
	<label>Edition <input bind:value={form.edition} maxlength="100" /></label>
	<label>ISBN <input bind:value={form.isbn} maxlength="32" /></label>
	<label>Language <input bind:value={form.language} maxlength="35" /></label>
</div>

<style>
	label,
	.field {
		display: grid;
		gap: var(--space-6);
		min-width: 0;
		font-size: var(--text-14);
		font-weight: 500;
		color: var(--muted);
	}
	input,
	textarea {
		width: 100%;
		min-width: 0;
	}
	.pair {
		display: grid;
		gap: var(--space-12);
		grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr));
	}
</style>
