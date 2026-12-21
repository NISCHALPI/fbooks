<script lang="ts">
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import { onMount } from 'svelte';
	import BookCover from '#lib/components/BookCover.svelte';
	import ReadingHeatmap from '#lib/components/ReadingHeatmap.svelte';

	type Stats = components['schemas']['Stats'];

	let stats = $state.raw<Stats | null>(null);
	let failed = $state(false);
	let hovered = $state<number | null>(null);

	async function load() {
		failed = false;
		const tz = Intl.DateTimeFormat().resolvedOptions().timeZone;
		let res = await server.GET('/api/stats', { params: { query: { tz } } }).catch(() => null);
		// A zone name the database doesn't know yet: UTC days are better than no page.
		if (res?.response.status === 422) res = await server.GET('/api/stats', {}).catch(() => null);
		if (res?.data) stats = res.data;
		else failed = true;
	}

	onMount(load);

	function duration(seconds: number): string {
		const minutes = Math.floor(seconds / 60);
		if (minutes < 1) return seconds > 0 ? '<1 min' : '0 min';
		const h = Math.floor(minutes / 60);
		return h ? `${h} h ${minutes % 60} min` : `${minutes} min`;
	}
	const days = (n: number) => `${n} ${n === 1 ? 'day' : 'days'}`;
	const date = (iso: string) =>
		new Date(`${iso}T00:00:00`).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });

	const max = $derived(Math.max(60, ...(stats?.days.map((d) => d.seconds) ?? [])));
</script>

<svelte:head><title>Reading stats · fbooks</title></svelte:head>

<div class="page-head"><h1>Reading</h1></div>

{#if failed}
	<p class="alert" role="alert">
		Couldn't load your stats. <button class="link" onclick={load}>Try again</button>
	</p>
{:else if !stats}
	<div class="grid gap-3 sm:grid-cols-3" aria-busy="true" aria-label="Loading stats">
		{#each { length: 3 } as _, i (i)}<div class="skeleton h-20"></div>{/each}
	</div>
{:else}
	<section aria-labelledby="continue">
		<h2 id="continue">Continue reading</h2>
		{#if stats.continue_reading.length === 0}
			<p class="muted">Books you're partway through will appear here. <a href="/library">Go to your library</a></p>
		{:else}
			<ul class="shelf">
				{#each stats.continue_reading as b (b.id)}
					<li>
						<a class="book" href="/read/{b.id}">
							<span class="block transition-transform duration-200 hover:-translate-y-1">
								<BookCover id={b.id} title={b.title} hasCover={b.has_cover} format={b.format} />
							</span>
							<span class="title">{b.title}</span>
							<span class="track" aria-hidden="true"><span style:width="{b.progress_percent ?? 0}%"></span></span>
							<span class="muted small">{Math.round(b.progress_percent ?? 0)}% read</span>
						</a>
					</li>
				{/each}
			</ul>
		{/if}
	</section>

	<dl class="tiles">
		<div class="card"><dt>Current streak</dt><dd data-testid="streak">{days(stats.current_streak)}</dd></div>
		<div class="card"><dt>Longest streak</dt><dd>{days(stats.longest_streak)}</dd></div>
		<div class="card"><dt>Last 7 days</dt><dd>{duration(stats.week_seconds)}</dd></div>
		<div class="card"><dt>All time</dt><dd>{duration(stats.total_seconds)}</dd></div>
		<div class="card"><dt>Books finished</dt><dd data-testid="finished">{stats.finished}</dd></div>
	</dl>

	<section class="card" aria-labelledby="year">
		<ReadingHeatmap active={stats.year} today={stats.days[stats.days.length - 1].day} />
	</section>

	<section class="card" aria-labelledby="month">
		<div class="chart-head">
			<h2 id="month">Last 30 days</h2>
			<span class="readout muted" data-testid="readout">
				{#if hovered !== null}
					{date(stats.days[hovered].day)}: {duration(stats.days[hovered].seconds)}
				{:else}
					{duration(stats.month_seconds)} in total
				{/if}
			</span>
		</div>
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div class="chart" aria-hidden="true" onpointerleave={() => (hovered = null)}>
			{#each stats.days as d, i (d.day)}
				<div class="col" class:on={hovered === i} class:last={i === stats.days.length - 1} onpointerenter={() => (hovered = i)}>
					{#if d.seconds > 0}<span class="mark" style:height="{Math.max(2, (d.seconds / max) * 100)}%"></span>{/if}
				</div>
			{/each}
		</div>
		<div class="axis muted small" aria-hidden="true">
			<span>{date(stats.days[0].day)}</span>
			<span>Today</span>
		</div>
		<details>
			<summary>Show as a table</summary>
			<table>
				<thead><tr><th scope="col">Day</th><th scope="col">Time read</th></tr></thead>
				<tbody>
					{#each [...stats.days].reverse() as d (d.day)}
						<tr><td>{date(d.day)}</td><td>{duration(d.seconds)}</td></tr>
					{/each}
				</tbody>
			</table>
		</details>
	</section>
{/if}

<style>
	section {
		margin-bottom: 1.5rem;
	}
	h2 {
		font-size: 1.2rem;
	}
	.small {
		font-size: 0.8rem;
	}
	.shelf {
		list-style: none;
		margin: 0 -1rem;
		padding: 0.5rem 1rem 0.75rem;
		display: flex;
		gap: 1.25rem;
		overflow-x: auto;
		scrollbar-width: none;
	}
	.shelf li {
		flex: 0 0 130px;
	}
	.book {
		display: grid;
		gap: 0.35rem;
		color: inherit;
		text-decoration: none;
	}
	.book .title {
		margin-top: 0.4rem;
	}
	.title {
		font-family: var(--serif);
		font-weight: 600;
		line-height: 1.25;
		display: -webkit-box;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		-webkit-box-orient: vertical;
		overflow: hidden;
	}
	.track {
		height: 4px;
		border-radius: 999px;
		background: var(--sunken);
		overflow: hidden;
	}
	.track span {
		display: block;
		height: 100%;
		background: var(--brass);
		border-radius: 999px;
	}
	.tiles {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
		gap: 0.75rem;
		margin: 0 0 1.5rem;
	}
	.tiles .card {
		padding: 1rem 1.1rem;
	}
	dt {
		font-size: 0.8rem;
		font-weight: 500;
		color: var(--muted);
	}
	dd {
		margin: 0.35rem 0 0;
		font-family: var(--serif);
		font-size: 1.5rem;
		font-weight: 600;
		letter-spacing: -0.01em;
		font-variant-numeric: tabular-nums;
	}
	.chart-head {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: 1rem;
		flex-wrap: wrap;
	}
	.readout {
		font-size: 0.9rem;
		font-variant-numeric: tabular-nums;
	}
	.chart {
		display: flex;
		gap: 3px;
		height: 160px;
		margin-top: 1rem;
		border-bottom: 1px solid var(--border-strong);
		/* Faint guide lines at a quarter, half and three quarters. */
		background-image: linear-gradient(to top, var(--border) 1px, transparent 1px);
		background-size: 100% 25%;
		background-position: bottom;
	}
	.col {
		flex: 1;
		min-width: 0;
		display: flex;
		align-items: flex-end;
		justify-content: center;
		border-radius: 4px 4px 0 0;
	}
	.col.on {
		background: color-mix(in srgb, var(--ink) 6%, transparent);
	}
	.mark {
		width: 100%;
		max-width: 22px;
		background: linear-gradient(to top, var(--accent), color-mix(in srgb, var(--accent) 75%, var(--surface)));
		border-radius: 5px 5px 1px 1px;
		transition: filter 0.12s;
	}
	.col.on .mark {
		filter: brightness(1.12);
	}
	.col.last .mark {
		background: var(--brass);
	}
	.axis {
		display: flex;
		justify-content: space-between;
		margin-top: 0.3rem;
	}
	details {
		margin-top: 0.75rem;
		font-size: 0.9rem;
	}
	table {
		border-collapse: collapse;
		margin-top: 0.5rem;
		font-variant-numeric: tabular-nums;
	}
	th,
	td {
		text-align: left;
		padding: 0.25rem 1.5rem 0.25rem 0;
		border-bottom: 1px solid var(--border);
	}
	.link {
		background: none;
		border: 0;
		padding: 0;
		color: var(--accent);
		text-decoration: underline;
		cursor: pointer;
		font: inherit;
	}
</style>
