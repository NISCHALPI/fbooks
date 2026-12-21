<script lang="ts">
	// A year of reading, one square per day, darker for longer. Weeks run Monday to Sunday.
	type Day = { day: string; seconds: number };

	let { active, today }: { active: Day[]; today: string } = $props();

	const iso = (d: Date) =>
		`${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
	const parse = (s: string) => new Date(`${s}T00:00:00`);

	// Minutes that make a square one shade darker.
	const STEPS = [1, 15, 30, 60];
	const level = (seconds: number) => STEPS.filter((m) => seconds >= m * 60).length;

	const weeks = $derived.by(() => {
		const seconds = new Map(active.map((d) => [d.day, d.seconds]));
		const end = parse(today);
		const start = new Date(end);
		start.setDate(end.getDate() - 52 * 7 - ((end.getDay() + 6) % 7)); // back to a Monday
		const out: { date: Date; key: string; seconds: number; future: boolean }[][] = [];
		for (let d = new Date(start); d <= end || out.at(-1)!.length < 7; d.setDate(d.getDate() + 1)) {
			if ((d.getDay() + 6) % 7 === 0) out.push([]);
			const key = iso(d);
			out.at(-1)!.push({ date: new Date(d), key, seconds: seconds.get(key) ?? 0, future: d > end });
		}
		return out;
	});

	// A month label over the first week that starts in it. A label needs about three columns, so the
	// first column's month is left out when the next month starts too soon after it.
	const months = $derived.by(() => {
		const starts = weeks.map((w, i) => i === 0 || w[0].date.getMonth() !== weeks[i - 1][0].date.getMonth());
		return weeks.map((w, i) => {
			if (!starts[i]) return '';
			if (i === 0 && starts.slice(1, 3).some(Boolean)) return '';
			return w[0].date.toLocaleDateString(undefined, { month: 'short' });
		});
	});

	const daysRead = $derived(active.length);
	let hovered = $state<{ key: string; seconds: number } | null>(null);

	function duration(s: number) {
		const m = Math.floor(s / 60);
		if (m < 1) return s > 0 ? 'under a minute' : 'no reading';
		const h = Math.floor(m / 60);
		return h ? `${h} h ${m % 60} min` : `${m} min`;
	}
	const long = (key: string) =>
		parse(key).toLocaleDateString(undefined, { weekday: 'short', month: 'short', day: 'numeric', year: 'numeric' });

	let scroller = $state<HTMLDivElement>();
	$effect(() => {
		// On narrow screens, start at the recent end.
		if (scroller) scroller.scrollLeft = scroller.scrollWidth;
	});
</script>

<div class="head">
	<h2 id="year">The past year</h2>
	<span class="readout muted" aria-live="polite">
		{#if hovered}
			{long(hovered.key)}: {duration(hovered.seconds)}
		{:else}
			{daysRead} {daysRead === 1 ? 'day' : 'days'} with reading
		{/if}
	</span>
</div>

<div class="scroller" bind:this={scroller}>
	<div class="heatmap" role="img" aria-label="Reading on {daysRead} of the last 365 days" style="--weeks:{weeks.length}">
		<div class="months" aria-hidden="true">
			{#each months as m, i (i)}<span>{m}</span>{/each}
		</div>
		<div class="days" aria-hidden="true"><span>Mon</span><span></span><span>Wed</span><span></span><span>Fri</span><span></span><span></span></div>
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div class="grid" aria-hidden="true" onpointerleave={() => (hovered = null)}>
			{#each weeks as w, wi (wi)}
				{#each w as d (d.key)}
					<span
						class="cell l{d.future ? 'x' : level(d.seconds)}"
						class:today={d.key === today}
						onpointerenter={() => (hovered = d.future ? null : d)}
					></span>
				{/each}
			{/each}
		</div>
	</div>
</div>

<div class="legend muted" aria-hidden="true">
	Less
	{#each [0, 1, 2, 3, 4] as l (l)}<span class="cell l{l}"></span>{/each}
	More
</div>

<style>
	.head {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--space-16);
		flex-wrap: wrap;
	}
	h2 {
		margin: 0;
		font-size: var(--text-20);
	}
	.readout {
		font-size: var(--text-14);
		font-variant-numeric: tabular-nums;
	}
	.scroller {
		overflow-x: auto;
		margin-top: var(--space-16);
		/* Room for the outline around today's square, which sits on the edge. */
		padding: 3px;
		margin-inline: -3px;
		scrollbar-width: thin;
		container-type: inline-size;
	}
	.heatmap {
		--gap: 3px;
		/* The squares size themselves to show the whole year with its day names; a screen too narrow
		   for that scrolls. */
		--cell: clamp(7px, calc((100cqw - 2.75rem) / var(--weeks) - var(--gap)), 13px);
		display: grid;
		grid-template-columns: auto 1fr;
		grid-template-rows: auto auto;
		column-gap: var(--space-8);
		row-gap: var(--space-6);
		width: max-content;
	}
	.months {
		grid-column: 2;
		display: grid;
		grid-template-columns: repeat(var(--weeks), var(--cell));
		gap: var(--gap);
		font-size: var(--text-11);
		color: var(--muted);
		white-space: nowrap;
	}
	.days {
		grid-row: 2;
		display: grid;
		grid-template-rows: repeat(7, var(--cell));
		gap: var(--gap);
		font-size: var(--text-11);
		line-height: var(--cell);
		color: var(--muted);
	}
	.grid {
		grid-row: 2;
		grid-column: 2;
		display: grid;
		grid-auto-flow: column;
		grid-template-rows: repeat(7, var(--cell));
		grid-auto-columns: var(--cell);
		gap: var(--gap);
	}
	.legend {
		--cell: 11px;
	}
	.cell {
		display: block;
		width: var(--cell);
		height: var(--cell);
		border-radius: 3px;
		background: var(--sunken);
		box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--ink) 5%, transparent);
	}
	.grid .cell:hover {
		outline: 1.5px solid var(--ink);
		outline-offset: 1px;
	}
	.cell.l1 {
		background: color-mix(in srgb, var(--accent) 30%, var(--sunken));
	}
	.cell.l2 {
		background: color-mix(in srgb, var(--accent) 55%, var(--sunken));
	}
	.cell.l3 {
		background: color-mix(in srgb, var(--accent) 80%, var(--sunken));
	}
	.cell.l4 {
		background: var(--accent);
	}
	.cell.lx {
		background: transparent;
		box-shadow: none;
	}
	.cell.today {
		outline: 1.5px solid var(--brass);
		outline-offset: 1px;
	}
	.legend {
		display: flex;
		align-items: center;
		justify-content: flex-end;
		gap: 3px;
		margin-top: var(--space-10);
		font-size: var(--text-11);
	}
	.legend .cell:first-of-type {
		margin-left: var(--space-6);
	}
	.legend .cell:last-of-type {
		margin-right: var(--space-6);
	}
</style>
