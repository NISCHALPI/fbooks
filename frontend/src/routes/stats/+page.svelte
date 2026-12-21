<script lang="ts">
	import { server } from '#lib/api/client.js';
	import type { components } from '#lib/api/server-schema.js';
	import { onMount } from 'svelte';
	import BookCover from '#lib/components/BookCover.svelte';
	import ReadingHeatmap from '#lib/components/ReadingHeatmap.svelte';
	import ScrollRow from '#lib/ui/ScrollRow.svelte';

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

	// The top of the chart: a round number of minutes, never so small that a short visit fills it.
	const SCALES = [10, 20, 30, 60, 120, 180, 240, 360, 480, 720, 960, 1440];
	const top = $derived.by(() => {
		const most = Math.max(0, ...(stats?.days.map((d) => d.seconds) ?? []));
		return (SCALES.find((minutes) => minutes * 60 >= most) ?? 1440) * 60;
	});
	const readDays = $derived([...(stats?.days ?? [])].reverse().filter((d) => d.seconds > 0));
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
			<ScrollRow>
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
			</ScrollRow>
		{/if}
	</section>

	<div class="tiles-wrap">
	<dl class="tiles">
		<div class="card"><dt>Current streak</dt><dd data-testid="streak">{days(stats.current_streak)}</dd></div>
		<div class="card"><dt>Longest streak</dt><dd>{days(stats.longest_streak)}</dd></div>
		<div class="card"><dt>Last 7 days</dt><dd>{duration(stats.week_seconds)}</dd></div>
		<div class="card"><dt>All time</dt><dd>{duration(stats.total_seconds)}</dd></div>
		<div class="card"><dt>Books finished</dt><dd data-testid="finished">{stats.finished}</dd></div>
	</dl>
	</div>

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
		<div class="plot">
			<div class="scale muted" aria-hidden="true" data-testid="scale">
				<span>{duration(top)}</span>
				<span>{duration(top / 2)}</span>
				<span>0</span>
			</div>
			<div class="chart" aria-hidden="true" onpointerleave={() => (hovered = null)}>
				{#each stats.days as d, i (d.day)}
					<div class="col" class:on={hovered === i} class:last={i === stats.days.length - 1} onpointerenter={() => (hovered = i)}>
						{#if d.seconds > 0}<span class="mark" style:height="{Math.max(2, (d.seconds / top) * 100)}%"></span>{/if}
					</div>
				{/each}
			</div>
			<div class="axis muted small" aria-hidden="true">
				<span>{date(stats.days[0].day)}</span>
				<span>Today</span>
			</div>
		</div>
		<details>
			<summary>Show as a table</summary>
			{#if readDays.length}
				<table>
					<thead><tr><th scope="col">Day</th><th scope="col">Time read</th></tr></thead>
					<tbody>
						{#each readDays as d (d.day)}
							<tr><td>{date(d.day)}</td><td>{duration(d.seconds)}</td></tr>
						{/each}
					</tbody>
				</table>
				<p class="muted small">Days without reading are left out.</p>
			{:else}
				<p class="muted">No reading in the last 30 days.</p>
			{/if}
		</details>
	</section>
{/if}

<style>
	section {
		margin-bottom: var(--space-24);
	}
	h2 {
		font-size: var(--text-20);
	}
	.small {
		font-size: var(--text-13);
	}
	.book {
		display: grid;
		gap: var(--space-6);
		color: inherit;
		text-decoration: none;
	}
	.book .title {
		margin-top: var(--space-6);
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
		overflow-wrap: anywhere;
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
	/* Five tiles: one row when they fit, else two columns with the last one across. */
	.tiles-wrap {
		container-type: inline-size;
		margin-bottom: var(--space-24);
	}
	.tiles {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--space-12);
		margin: 0;
	}
	.tiles > :last-child {
		grid-column: 1 / -1;
	}
	@container (min-width: 620px) {
		.tiles {
			grid-template-columns: repeat(5, minmax(0, 1fr));
		}
		.tiles > :last-child {
			grid-column: auto;
		}
	}
	.tiles .card {
		padding: var(--space-16) var(--space-16);
	}
	dt {
		font-size: var(--text-13);
		font-weight: 500;
		color: var(--muted);
	}
	dd {
		margin: var(--space-6) 0 0;
		font-family: var(--serif);
		font-size: var(--text-24);
		font-weight: 600;
		letter-spacing: -0.01em;
		font-variant-numeric: tabular-nums;
	}
	.chart-head {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--space-16);
		flex-wrap: wrap;
	}
	.readout {
		font-size: var(--text-14);
		font-variant-numeric: tabular-nums;
	}
	.plot {
		display: grid;
		grid-template-columns: auto minmax(0, 1fr);
		column-gap: var(--space-10);
		margin-top: var(--space-20);
	}
	/* Each label sits level with its line: the top, the middle and the bottom of the chart. */
	.scale {
		display: flex;
		flex-direction: column;
		justify-content: space-between;
		align-items: flex-end;
		/* Half a line past each end, so the middle of each label is on its line. */
		height: calc(160px + 1.2em);
		margin-block: -0.6em;
		font-size: var(--text-12);
		line-height: 1.2;
		white-space: nowrap;
		font-variant-numeric: tabular-nums;
	}
	.axis {
		grid-column: 2;
	}
	.chart {
		display: flex;
		gap: 3px;
		height: 160px;
		border-top: 1px solid var(--border);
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
		margin-top: var(--space-6);
	}
	details {
		margin-top: var(--space-12);
		font-size: var(--text-14);
	}
	table {
		width: 100%;
		max-width: 26rem;
		border-collapse: collapse;
		margin-top: var(--space-8);
		font-variant-numeric: tabular-nums;
	}
	th,
	td {
		text-align: left;
		padding: var(--space-6) 0;
		border-bottom: 1px solid var(--border);
	}
	th {
		font-size: var(--text-13);
		font-weight: 500;
		color: var(--muted);
	}
	th:last-child,
	td:last-child {
		text-align: right;
	}
</style>
