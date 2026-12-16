<script lang="ts">
  import { untrack } from 'svelte';
  import PropertyGroup from '../kit/PropertyGroup.svelte';
  import PropertyRow from '../kit/PropertyRow.svelte';
  import Select from '../kit/Select.svelte';
  import Tooltip from '../kit/Tooltip.svelte';
  import Toggle from '../kit/Toggle.svelte';
  import { groups } from './groups.svelte';
  import { viewBoxOf } from './model';
  import { summarise } from './summary';
  import type { EditorStore } from './store.svelte';
  import { GRID_STEPS, type ViewState } from './view.svelte';

  interface Props {
    store: EditorStore;
    view: ViewState;
  }

  let { store, view }: Props = $props();

  const STEPS = GRID_STEPS.map((step) => ({ id: String(step), label: String(step) }));

  let root = $derived(store.root);
  let box = $derived(root ? viewBoxOf(root) : null);
  let title = $derived(root?.children.find((c) => c.name === 'title')?.text ?? '');
  let summary = $derived(root ? summarise(root) : { objects: 0, bound: 0 });
  const titleTip = $props.id();
  let diagnostics = $derived(store.phase === 'invalid' ? store.invalid.length : store.refusals.length);
  let step = $state(untrack(() => String(view.step)));

  $effect(() => {
    step = String(view.step);
  });

  const COUNTS = $derived<[string, string, number][]>([
    ['objects', 'Objects', summary.objects],
    ['bound', 'Bound', summary.bound],
    ['unbound', 'Not bound', summary.objects - summary.bound],
    ['diagnostics', 'Diagnostics', diagnostics],
  ]);
</script>

<PropertyGroup title="Page" bind:open={groups.page}>
  <PropertyRow label="Title" hint="The page's title element, shown on the Mimics screen. Set it in the file: no edit operation writes it.">
    {#snippet children()}<Tooltip label="{title} (read-only: the title is edited in the file)" id={titleTip} wide shrink><span class="value title" aria-describedby={titleTip} data-testid="page-title">{title}</span></Tooltip>{/snippet}
  </PropertyRow>
  <PropertyRow label="Size" hint="From the viewBox, in user units.">
    {#snippet children()}<span class="value" data-testid="page-size">{box ? `${box[2]} × ${box[3]}` : '—'}</span>{/snippet}
  </PropertyRow>
  <PropertyRow label="Grid">
    {#snippet children(id)}<Toggle {id} label="Show the grid and snap to it" hideLabel checked={view.grid} onchange={() => view.toggleGrid()} />{/snippet}
  </PropertyRow>
  <PropertyRow label="Grid step" hint="In user units: nudges and snaps go by it.">
    {#snippet children(id)}<Select {id} label="Grid step" size="sm" options={STEPS} bind:value={step} disabled={!view.grid} onchange={(v) => view.setStep(Number(v))} />{/snippet}
  </PropertyRow>
</PropertyGroup>
<PropertyGroup title="Summary" bind:open={groups.summary}>
  {#each COUNTS as [id, label, count] (id)}
    <PropertyRow label={label}>
      {#snippet children()}<span class="value" data-testid="page-count-{id}">{count}</span>{/snippet}
    </PropertyRow>
  {/each}
</PropertyGroup>

<style>
  .value {
    font-variant-numeric: tabular-nums;
  }
  .title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
