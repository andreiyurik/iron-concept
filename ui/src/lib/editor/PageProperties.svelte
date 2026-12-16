<script lang="ts">
  import { untrack } from 'svelte';
  import PropertyGroup from '../kit/PropertyGroup.svelte';
  import PropertyRow from '../kit/PropertyRow.svelte';
  import Select from '../kit/Select.svelte';
  import Toggle from '../kit/Toggle.svelte';
  import { groups } from './groups.svelte';
  import { bindings, flatten, viewBoxOf } from './model';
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
  let elements = $derived(root ? flatten(root).filter((n) => n.path.length > 0) : []);
  let bound = $derived(elements.filter((n) => bindings(n).length > 0).length);
  let diagnostics = $derived(store.phase === 'invalid' ? store.invalid.length : store.refusals.length);
  let step = $state(untrack(() => String(view.step)));

  $effect(() => {
    step = String(view.step);
  });

  const COUNTS = $derived<[string, number][]>([
    ['Elements', elements.length],
    ['Bound', bound],
    ['Unbound', elements.length - bound],
    ['Diagnostics', diagnostics],
  ]);
</script>

<PropertyGroup title="Page" bind:open={groups.page}>
  <PropertyRow label="Title" hint="The page's title element, shown on the Mimics screen. Set it in the file: no edit operation writes it.">
    {#snippet children()}<span class="value title" data-testid="page-title">{title}</span>{/snippet}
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
  {#each COUNTS as [label, count] (label)}
    <PropertyRow label={label}>
      {#snippet children()}<span class="value" data-testid="page-count-{label.toLowerCase()}">{count}</span>{/snippet}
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
