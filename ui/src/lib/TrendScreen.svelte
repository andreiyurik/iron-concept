<script lang="ts">
  import type { Area } from './areas';
  import type { TagInfo } from './types';
  import { tagLabel } from './display';
  import { router } from './route.svelte';
  import { titles } from './titles.svelte';
  import { MAX_PENS, RANGES } from './trend';
  import Checkbox from './kit/Checkbox.svelte';
  import Panel from './kit/Panel.svelte';
  import SegmentedControl from './kit/SegmentedControl.svelte';
  import TrendView from './TrendView.svelte';

  let { areas, byPath, param }: { areas: Area[]; byPath: Map<string, TagInfo>; param: string } = $props();

  let range = $state(RANGES[0]);
  let follow = $state(true);
  let rangeLabel = $state(RANGES[0].label);
  const rangeChoices = RANGES.map((r) => ({ id: r.label, label: r.label }));

  let selected = $derived(param.split(',').filter((path) => byPath.has(path)).slice(0, MAX_PENS));

  function choose(path: string, on: boolean): void {
    router.go('trends', (on ? [...selected, path] : selected.filter((p) => p !== path)).join(','));
  }
</script>

<div class="trends" data-testid="trend-screen">
  <Panel title="Pens" plantData={false}>
    {#snippet actions()}<span class="muted">{selected.length} of {MAX_PENS}</span>{/snippet}
    {#each areas as area (area.name)}
      <fieldset>
        <legend class="subheading">{titles.of(area.name)}</legend>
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
    {#if selected.length === 0}
      <p class="muted" data-testid="trend-empty">Choose up to {MAX_PENS} tags to plot.</p>
    {:else}
      <TrendView paths={selected} {byPath} {range} {follow} />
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
