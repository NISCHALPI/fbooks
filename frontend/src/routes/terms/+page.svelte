<script module lang="ts">
	// Set from agreeing until the library opens. Agreeing brings in the full app around this page,
	// which shows it afresh for a moment; it should still be the agreeing page then.
	let agreedJustNow = false;
</script>

<script lang="ts">
	import { DOWNLOAD_URL, deleteAccount } from '#lib/account.js';
	import { server } from '#lib/api/client.js';
	import { session } from '#lib/session.svelte.js';
	import { goto } from '$app/navigation';
	import { onMount } from 'svelte';

	type Block = { heading: string } | { items: string[] } | { paragraph: string };

	let version = $state<number | null>(null);
	let blocks = $state.raw<Block[]>([]);
	let error = $state('');
	let busy = $state(false);
	// Agreed already: the same text, to read again, with nothing to agree to.
	const agreed = $derived(!!session.user?.terms_accepted && !agreedJustNow);

	/** The text uses only headings, lists and paragraphs. */
	function parse(text: string): Block[] {
		const out: Block[] = [];
		for (const line of text.split('\n')) {
			const last = out.at(-1);
			if (line.startsWith('## ')) out.push({ heading: line.slice(3) });
			else if (line.startsWith('- ')) {
				if (last && 'items' in last) last.items.push(line.slice(2));
				else out.push({ items: [line.slice(2)] });
			} else if (line.trim()) out.push({ paragraph: line });
		}
		return out;
	}

	async function load() {
		const res = await server.GET('/api/terms').catch(() => null);
		if (res?.data) {
			version = res.data.version;
			blocks = parse(res.data.text);
		} else error = 'Couldn’t load the terms. Reload the page to try again.';
	}
	onMount(load);

	async function agree() {
		if (version === null) return;
		busy = true;
		error = '';
		const res = await server.POST('/api/auth/accept-terms', { body: { version } }).catch(() => null);
		if (res?.response.ok) {
			agreedJustNow = true;
			try {
				await session.load();
				await goto('/library');
			} finally {
				agreedJustNow = false;
			}
		} else if (res?.response.status === 409) {
			await load();
			error = 'The terms have just changed. Please read them again.';
		} else error = 'That didn’t work. Try again.';
		busy = false;
	}

	async function signOut() {
		await session.logout();
		await goto('/login');
	}
</script>

<svelte:head><title>Terms · fbooks</title></svelte:head>

<article class="terms">
	<h1>Terms and privacy</h1>
	{#if agreed}
		<p class="muted">You agreed to these. They’re here to read again whenever you like.</p>
	{:else}
		<p class="muted">Please read this before you start. You need to agree to use fbooks.</p>
	{/if}

	{#each blocks as block, i (i)}
		{#if 'heading' in block}
			<h2>{block.heading}</h2>
		{:else if 'items' in block}
			<ul>
				{#each block.items as item, j (j)}<li>{item}</li>{/each}
			</ul>
		{:else}
			<p>{block.paragraph}</p>
		{/if}
	{/each}

	{#if agreed}
		<p class="back"><a href="/account">Back to your account</a></p>
	{:else}
		{#if error}<p class="alert" role="alert">{error}</p>{/if}
		<div class="actions">
			<button class="btn" onclick={agree} disabled={busy || version === null}>I agree</button>
			<button class="btn secondary" onclick={signOut}>Sign out</button>
		</div>

		<div class="decline">
			<p class="muted">Not agreeing? You can still take your books with you, and leave.</p>
			<a class="btn secondary" href={DOWNLOAD_URL} download>Download my books</a>
			{#if session.user?.role !== 'owner'}
				<button class="btn secondary" onclick={deleteAccount}>Delete my account</button>
			{/if}
		</div>
	{/if}
</article>

<style>
	.terms {
		line-height: 1.55;
		max-width: 40rem;
	}
	.back {
		margin-top: var(--space-28);
	}
	h1 {
		font-size: var(--text-24);
		margin: 0 0 var(--space-4);
	}
	h2 {
		font-size: var(--text-16);
		margin: var(--space-24) 0 var(--space-6);
	}
	ul {
		margin: 0;
		padding-left: var(--space-20);
		list-style: disc;
		display: grid;
		gap: var(--space-6);
	}
	.actions {
		display: flex;
		gap: var(--space-12);
		margin-top: var(--space-28);
	}
	.decline {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-12);
		margin-top: var(--space-32);
		padding-top: var(--space-16);
		border-top: 1px solid var(--border);
	}
	.decline p {
		flex-basis: 100%;
		margin: 0;
	}
</style>
