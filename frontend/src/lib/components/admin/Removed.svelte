<script lang="ts">
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Archive from '@lucide/svelte/icons/archive';
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import { fullDate } from '#lib/time.js';
	import { onMount } from 'svelte';

	type Removed = components['schemas']['RemovedBook'];

	let books = $state.raw<Removed[] | null>(null);
	let error = $state('');

	onMount(async () => {
		const res = await server.GET('/api/admin/removed-books').catch(() => null);
		if (res?.data) books = res.data;
		else error = 'Couldn’t load removed books.';
	});
</script>

{#if error}<p class="alert" role="alert">{error}</p>{/if}

{#if books && !books.length}
	<EmptyState icon={Archive} title="Nothing here" compact>
		Books removed from the catalog that members still have are listed here.
	</EmptyState>
{/if}
<ul>
	{#each books ?? [] as b (b.id)}
		<li class="card" data-testid="removed">
			<a href="/book/{b.id}"><strong>{b.title}</strong></a>
			<div class="muted small">
				{b.author} · removed {fullDate(b.removed_at)} · still in {b.readers}
				{b.readers === 1 ? 'library' : 'libraries'}
			</div>
		</li>
	{/each}
</ul>

<style>
	ul {
		list-style: none;
		padding: 0;
		margin: 0;
		display: grid;
		gap: var(--space-8);
	}
	li {
		padding: var(--space-12) var(--space-16);
		overflow-wrap: anywhere;
	}
	.small {
		font-size: var(--text-14);
	}
</style>
