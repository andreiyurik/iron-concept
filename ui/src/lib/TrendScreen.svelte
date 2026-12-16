<script lang="ts">
  import type { Area } from './areas';
  import type { Point, TagInfo } from './types';
  import { humanize, tagLabel } from './display';
  import { fetchPoints } from './history';
  import { router } from './route.svelte';
  import { align, type Columns, MAX_PENS, RANGES } from './trend';
  import Checkbox from './kit/Checkbox.svelte';
  import Panel from './kit/Panel.svelte';
  import SegmentedControl from './kit/SegmentedControl.svelte';
  import TrendChart from './TrendChart.svelte';

  let { areas, byPath, param }: { areas: Area[]; byPath: Map<string, TagInfo>; param: string } = $props();

  let range = $state(RANGES[0]);
  let follow = $state(true);
  let loaded = $state<{ paths: string[]; from: number; to: number; data: Columns }>({ paths: [], from: 0, to: 0, data: [[]] });
  let lastPoints = new Map<string, Point[]>();
  let unavailable = $state(0);
  let rangeLabel = $state(RANGES[0].label);
  const rangeChoices = RANGES.map((r) => ({ id: r.label, label: r.label }));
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
  <Panel title="Pens">
    {#snippet actions()}<span class="muted">{selected.length} of {MAX_PENS}</span>{/snippet}
    {#each areas as area (area.name)}
      <fieldset>
        <legend class="subheading">{humanize(area.name)}</legend>
        {#each area.tags as tag (tag.path)}
          <Checkbox
            label={tagLabel(tag.path)}
            checked={selected.includes(tag.path)}
            disabled={!selected.includes(tag.path) && selected.length >= MAX_PENS}
            onchange={(on) => choose(tag.path, on)}
            testid="pen-choice-{tag.path}"
          />
        {/each}
      </fieldset>
    {/each}
  </Panel>

  <Panel title="Trends">
    <div class="controls">
      <SegmentedControl label="Time range" options={rangeChoices} bind:value={rangeLabel} testid="range" onchange={(id) => (range = RANGES.find((r) => r.label === id) ?? range)} />
      <Checkbox label="Follow live" bind:checked={follow} testid="follow" />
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
  </Panel>
</div>

<style>
  .trends {
    display: grid;
    grid-template-columns: 14rem minmax(0, 1fr);
    gap: var(--space-3);
    align-items: start;
  }
  fieldset {
    display: flex;
    flex-direction: column;
    margin: 0;
    padding: 0;
    border: none;
  }
  legend {
    padding: 0;
    margin: 0 0 var(--space-1);
  }
  fieldset + fieldset {
    margin-top: var(--space-3);
  }
  .controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-4);
    margin-bottom: var(--space-3);
  }
  @media (max-width: 900px) {
    .trends {
      grid-template-columns: 1fr;
    }
  }
</style>
