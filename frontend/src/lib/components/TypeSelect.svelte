<script lang="ts">
	// Picks what kind of document a book is, or "No type".
	import Select from '#lib/ui/Select.svelte';
	import { TYPES, type DocumentType } from '#lib/documentTypes.js';

	let {
		value,
		onchange,
		label = 'Type',
		empty = 'No type',
		quiet = false,
		full = false,
		align = 'start'
	}: {
		value: DocumentType | null;
		onchange: (type: DocumentType | null) => void;
		label?: string;
		/** What having no type is called here. */
		empty?: string;
		quiet?: boolean;
		full?: boolean;
		align?: 'start' | 'end';
	} = $props();

	const options = $derived([{ value: '' as const, label: empty }, ...TYPES]);
</script>

<Select value={value ?? ''} {options} {label} {quiet} {full} {align} onchange={(v) => onchange(v || null)} />
