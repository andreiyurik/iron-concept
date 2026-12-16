<script lang="ts">
  import StatusBar from '../kit/StatusBar.svelte';
  import StatusSegment from '../kit/StatusSegment.svelte';
  import { diagnosticCount, diagnosticsSummary } from './diagnostics';
  import { rowName } from './describe';
  import { number } from './model';
  import type { EditorStore } from './store.svelte';
  import type { ViewState } from './view.svelte';

  interface Props {
    store: EditorStore;
    view: ViewState;
    open: boolean;
  }

  let { store, view, open = $bindable() }: Props = $props();

  let node = $derived(store.selectedNode);
  let selection = $derived(
    store.mode !== 'edit' ? 'Run mode' : node ? `${rowName(node).name} · ${node.name}` : store.selection.length > 1 ? `${store.selection.length} elements` : 'Nothing selected',
  );
  let pointer = $derived(store.pointerAt ? `x ${number(Math.round(store.pointerAt.x * 10) / 10)}   y ${number(Math.round(store.pointerAt.y * 10) / 10)}` : 'x —   y —');
  let faulty = $derived(diagnosticCount(store) > 0);
  let region: HTMLElement;

  export function element(): HTMLElement {
    return region;
  }

  export function focus(): void {
    (region.querySelector<HTMLElement>('button') ?? region).focus();
  }
</script>

<div bind:this={region} class="status" data-region="diagnostics" tabindex="-1" data-testid="status-region">
  <StatusBar label="Status">
    <StatusSegment label="Selection" grow><span data-testid="status-selection" data-count={store.selection.length}>{selection}</span></StatusSegment>
    {#if view.tool}
      <StatusSegment label="Insert tool"><span role="status" data-testid="insert-armed">{view.tool === 'text' ? 'Click' : 'Drag'} on the page · Esc cancels</span></StatusSegment>
    {/if}
    <StatusSegment label="Pointer, in page units"><span class="pointer" data-testid="status-pointer">{pointer}</span></StatusSegment>
    <StatusSegment label="Zoom"><span data-testid="status-zoom">{view.readout}</span></StatusSegment>
    <StatusSegment label="Grid step, in user units"><span data-testid="status-grid">{view.grid ? `Grid ${view.step}` : 'Grid off'}</span></StatusSegment>
    <StatusSegment label="Show or hide the diagnostics" icon={faulty ? 'warning-filled' : undefined} onclick={() => (open = !open)}>
      <span class:fault={faulty} data-testid="diagnostics-summary">{diagnosticsSummary(store)}</span>
    </StatusSegment>
  </StatusBar>
</div>

<style>
  .pointer {
    display: inline-block;
    min-width: 8rem;
    white-space: pre;
  }
  .fault {
    color: var(--fault);
    font-weight: var(--weight-semibold);
  }
</style>
