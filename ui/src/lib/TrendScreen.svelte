<script lang="ts">
  import type { Area } from './areas';
  import type { Point, TagInfo } from './types';
  import { humanize, tagLabel } from './display';
  import { fetchPoints } from './history';
  import { router } from './route.svelte';
  import { align, type Columns, MAX_PENS, RANGES } from './trend';
  import TrendChart from './TrendChart.svelte';

  let { areas, byPath, param }: { areas: Area[]; byPath: Map<string, TagInfo>; param: string } = $props();

  let range = $state(RANGES[0]);
  let follow = $state(true);
  let loaded = $state<{ paths: string[]; from: number; to: number; data: Columns }>({ paths: [], from: 0, to: 0, data: [[]] });
  let lastPoints = new Map<string, Point[]>();
  let unavailable = $state(0);
  let generation = 0;

  let selected = $derived(param.split(',').filter((path) => byPath.has(path)).slice(0, MAX_PENS));
  let loadedForSelection = $derived(loaded.paths.join(',') === selected.join(','));
  let pens = $derived(selected.map((path) => ({ path, label: tagLabel(path), unit: byPath.get(path)?.unit ?? null })));

  function choose(path: string, on: boolean): void {
    router.go('trends', (on ? [...selected, path] : selected.filter((p) => p !== path)).join(','));
  }

  async function refresh(paths: string[], chosen: (typeof RANGES)[number]): Promise<void> {
    const mine = ++generation;
    const to = Date.now();
    const from = to - chosen.ms;
    const results = await Promise.all(paths.map((path) => fetchPoints(path, from, to, chosen.width)));
    if (mine !== generation) return;
    unavailable = results.filter((r) => r === null).length;
    const kept = results.map((points, index) => points ?? lastPoints.get(paths[index]) ?? []);
    lastPoints = new Map(paths.map((path, index) => [path, kept[index]]));
    loaded = { paths, from, to, data: align(kept, from, to) };
  }

  $effect(() => {
    const paths = selected;
    const chosen = range;
    if (paths.length === 0) {
      generation++;
      loaded = { paths: [], from: 0, to: 0, data: [[]] };
      lastPoints = new Map();
      return;
    }
    void refresh(paths, chosen);
    if (!follow) return;
    const timer = setInterval(() => void refresh(paths, chosen), chosen.refreshMs);
    return () => clearInterval(timer);
  });
</script>

<div class="trends" data-testid="trend-screen">
  <section class="panel picker" aria-labelledby="pens-heading">
    <h2 class="panel-title" id="pens-heading">Pens <span class="muted">{selected.length} of {MAX_PENS}</span></h2>
    {#each areas as area (area.name)}
      <fieldset>
        <legend class="subheading">{humanize(area.name)}</legend>
        {#each area.tags as tag (tag.path)}
          <label>
            <input
              type="checkbox"
              checked={selected.includes(tag.path)}
              disabled={!selected.includes(tag.path) && selected.length >= MAX_PENS}
              onchange={(event) => choose(tag.path, event.currentTarget.checked)}
              data-testid="pen-choice-{tag.path}"
            />
            {tagLabel(tag.path)}
          </label>
        {/each}
      </fieldset>
    {/each}
  </section>

  <section class="panel chart" aria-labelledby="trend-heading">
    <h2 class="panel-title" id="trend-heading">Trends</h2>
    <div class="controls">
      <div class="ranges" role="group" aria-label="Time range">
        {#each RANGES as r (r.label)}
          <button type="button" aria-pressed={range === r} onclick={() => (range = r)} data-testid="range-{r.label}">{r.label}</button>
        {/each}
      </div>
      <label><input type="checkbox" bind:checked={follow} data-testid="follow" /> Follow live</label>
      <span class="muted">{range.width === 'raw' ? 'raw samples' : '1-minute averages'}; bad data is a gap</span>
    </div>
    {#if unavailable > 0}
      <p class="banner fault-text" role="alert">History could not be read for {unavailable} {unavailable === 1 ? 'pen' : 'pens'}.</p>
    {/if}
    {#if pens.length === 0}
      <p class="muted" data-testid="trend-empty">Choose up to {MAX_PENS} tags to plot.</p>
    {:else if loadedForSelection}
      <TrendChart {pens} data={loaded.data} from={loaded.from} to={loaded.to} />
    {:else}
      <p class="muted">Loading history…</p>
    {/if}
  </section>
</div>

<style>
  .trends {
    display: grid;
    grid-template-columns: 14rem minmax(0, 1fr);
    gap: var(--space-3);
    align-items: start;
  }
  fieldset {
    margin: 0;
    padding: 0;
    border: none;
  }
  .picker label {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: 2px 0;
    font-size: var(--text-sm);
  }
  .picker input {
    min-height: 0;
  }
  .controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-4);
    margin-bottom: var(--space-3);
  }
  .controls label {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--text-sm);
  }
  .ranges {
    display: flex;
  }
  .ranges button {
    border-radius: 0;
  }
  .ranges button[aria-pressed='true'] {
    border-color: var(--text);
    background: var(--text);
    color: var(--surface);
  }
  @media (max-width: 900px) {
    .trends {
      grid-template-columns: 1fr;
    }
  }
</style>
