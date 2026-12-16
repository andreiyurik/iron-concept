<script lang="ts">
  import type { Action } from './actions.svelte';
  import type { ActionId } from './keys';
  import type { EditorStore } from './store.svelte';
  import ToolButton from './ToolButton.svelte';
  import type { ViewState } from './view.svelte';

  interface Props {
    store: EditorStore;
    view: ViewState;
    actions: Map<ActionId, Action>;
    box: readonly [number, number, number, number];
    showUnbound: boolean;
  }

  let { store, view, actions, box, showUnbound = $bindable() }: Props = $props();

  let editing = $derived(store.mode === 'edit');
  let count = $derived(store.selection.length);
</script>

<header class="toolbar" role="toolbar" aria-label="Arrange" data-testid="page-toolbar">
  <h2 class="subheading">Page {box[2]} × {box[3]}</h2>
  {#if editing}
    <div class="group" role="group" aria-label="Edit">
      <ToolButton action={actions.get('duplicate')} icon="duplicate" {store} />
      <ToolButton action={actions.get('delete')} icon="delete" {store} />
      <ToolButton action={actions.get('menu')} icon="more" {store} />
    </div>
    <span class="selected muted" data-testid="selection-count">{count === 0 ? 'nothing selected' : count === 1 ? '1 selected' : `${count} selected`}</span>
    <label class="muted unbound"><input type="checkbox" bind:checked={showUnbound} data-testid="show-unbound" /> show unbound</label>
  {:else}
    <span class="muted run">Run: the page behaves as the operator's; a command asks for confirmation.</span>
  {/if}
  <div class="view" role="group" aria-label="View">
    <ToolButton action={actions.get('grid')} icon="grid" {store} pressed={view.grid} />
    <select aria-label="Grid step" title="Grid step, in user units: nudges and snaps go by it" value={view.step} onchange={(e) => view.setStep(Number(e.currentTarget.value))} disabled={!view.grid} data-testid="grid-step">
      {#each [1, 2, 5, 10, 20, 50] as step (step)}<option value={step}>{step}</option>{/each}
    </select>
    <span class="divider" aria-hidden="true"></span>
    <ToolButton action={actions.get('zoom-out')} icon="zoom-out" {store} />
    <output class="zoom" aria-label="Zoom" title="Zoom: 100 % is one user unit per CSS pixel" data-testid="zoom-readout">{view.readout}</output>
    <ToolButton action={actions.get('zoom-in')} icon="zoom-in" {store} />
    <ToolButton action={actions.get('zoom-fit')} icon="zoom-fit" {store} pressed={view.fitted} />
    <button type="button" class="actual" onclick={() => view.actual()} title={actions.get('zoom-actual')?.title} data-testid="action-zoom-actual">1:1</button>
  </div>
</header>

<style>
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1) var(--space-3);
    min-height: 2.5rem;
    padding: var(--space-1) var(--space-4);
    border-bottom: 1px solid var(--line);
    background: var(--surface);
  }
  .subheading {
    margin: 0 var(--space-2) 0 0;
    font-size: var(--text-xs);
    white-space: nowrap;
  }
  .group,
  .view {
    display: flex;
    align-items: center;
    gap: 1px;
  }
  .selected {
    min-width: 5rem;
    font-size: var(--text-xs);
  }
  .unbound {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    font-size: var(--text-xs);
    white-space: nowrap;
  }
  .run {
    font-size: var(--text-xs);
  }
  .view {
    margin-left: auto;
    gap: 2px;
  }
  select {
    min-height: 1.75rem;
    padding: 0 var(--space-1);
    font-size: var(--text-xs);
  }
  .divider {
    width: 1px;
    height: 1.25rem;
    margin: 0 var(--space-2);
    background: var(--line);
  }
  .zoom {
    min-width: 3.25rem;
    font-size: var(--text-xs);
    font-weight: 600;
    text-align: center;
  }
  .actual {
    min-width: 2rem;
    padding: 0 var(--space-1);
    border-color: transparent;
    background: transparent;
    font-size: var(--text-xs);
  }
  .actual:hover {
    border-color: var(--line);
  }
  @media (max-width: 1320px) {
    .selected {
      display: none;
    }
    .toolbar {
      gap: var(--space-1) var(--space-2);
    }
    .divider {
      margin: 0 var(--space-1);
    }
  }
</style>
