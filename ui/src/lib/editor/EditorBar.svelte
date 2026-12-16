<script lang="ts">
  import { href } from '../route.svelte';
  import type { Action } from './actions.svelte';
  import ArrangeTools from './ArrangeTools.svelte';
  import type { ActionId } from './keys';
  import type { Operations } from './operations.svelte';
  import type { EditorStore, Mode } from './store.svelte';

  interface Props {
    store: EditorStore;
    ops: Operations;
    actions: Map<ActionId, Action>;
    simulated: boolean;
    changes: boolean;
  }

  let { store, ops, actions, simulated, changes = $bindable() }: Props = $props();

  const MODES: { mode: Mode; label: string }[] = [
    { mode: 'edit', label: 'Edit' },
    { mode: 'run', label: 'Run' },
  ];

  let undoing = $derived(store.undoStack.at(-1));
  let redoing = $derived(store.redoStack.at(-1));

  let region: HTMLElement;

  export function element(): HTMLElement {
    return region;
  }

  export function focus(): void {
    (region.querySelector<HTMLElement>('button:not(:disabled), input:not(:disabled)') ?? region).focus();
  }
</script>

<div class="bar" bind:this={region} role="toolbar" aria-label="Editor" data-region="bar" tabindex="-1" data-testid="editor-bar">
  <nav class="crumb" aria-label="Breadcrumb">
    <a href={href('mimics', store.name)}>Mimics</a><span aria-hidden="true">›</span>
    <h1>{store.name}</h1>
  </nav>
  <div class="modes" role="group" aria-label="Mode (Ctrl+Enter toggles)">
    {#each MODES as m (m.mode)}
      <button
        type="button"
        class:primary={store.mode === m.mode}
        aria-pressed={store.mode === m.mode}
        onclick={() => store.setMode(m.mode)}
        title="{m.label} mode (Ctrl+Enter toggles)"
        data-testid="mode-{m.mode}">{m.label}</button
      >
    {/each}
  </div>
  {#if simulated}<span class="badge dashed" title="Values come from the iron dev simulator" data-testid="simulated">SIMULATED</span>{/if}
  {#if store.readOnly}<span class="badge inverted" data-testid="read-only">READ-ONLY</span>{/if}
  <span class="divider" aria-hidden="true"></span>
  <button
    type="button"
    onclick={() => void store.undo()}
    disabled={!undoing || !store.editable}
    title={undoing ? `Undo the ${undoing.label} (Ctrl+Z)` : 'Nothing to undo (Ctrl+Z)'}
    data-testid="undo">Undo</button
  >
  <button
    type="button"
    onclick={() => void store.redo()}
    disabled={!redoing || !store.editable}
    title={redoing ? `Redo the ${redoing.label} (Ctrl+Y)` : 'Nothing to redo (Ctrl+Y)'}
    data-testid="redo">Redo</button
  >
  {#if store.mode === 'edit'}<ArrangeTools {store} {ops} {actions} />{/if}
  <p class="status" role="status" title={store.readOnly || store.status} data-testid="write-status" data-writing={store.busy}>
    {#if store.readOnly}{store.readOnly}{:else}{store.status}{/if}
  </p>
  <button
    type="button"
    class="changes"
    aria-expanded={changes}
    aria-controls="changes-panel"
    onclick={() => (changes = !changes)}
    title="What this editing session changed in {store.file}, step by step and as a diff"
    data-testid="changes-toggle">Changes · <span data-testid="changes-steps-count">{store.undoStack.length}</span></button
  >
</div>

<style>
  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    min-height: 2.75rem;
    padding: var(--space-2) var(--space-4);
    border-bottom: 1px solid var(--line);
    background: var(--surface);
  }
  .crumb {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
    margin-right: var(--space-2);
  }
  .crumb a {
    color: var(--muted);
    font-size: var(--text-md);
    text-decoration: none;
  }
  .crumb a:hover {
    color: var(--text);
    text-decoration: underline;
  }
  .crumb span {
    color: var(--muted);
  }
  h1 {
    font-size: var(--text-lg);
    font-weight: 700;
  }
  .modes {
    display: flex;
  }
  .modes button {
    min-width: 3.75rem;
  }
  .modes button:first-child {
    border-radius: var(--radius-sm) 0 0 var(--radius-sm);
  }
  .modes button:last-child {
    margin-left: -1px;
    border-radius: 0 var(--radius-sm) var(--radius-sm) 0;
  }
  .divider {
    width: 1px;
    height: 1.5rem;
    margin: 0 var(--space-1);
    background: var(--line);
  }
  .changes {
    flex: none;
  }
  .changes[aria-expanded='true'] {
    border-color: var(--text);
  }
  .status {
    flex: 1 1 0;
    min-width: 4rem;
    margin-left: auto;
    overflow: hidden;
    color: var(--muted);
    font-size: var(--text-sm);
    text-align: right;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  @media (max-width: 1480px) {
    .crumb a,
    .crumb span {
      display: none;
    }
    .modes button {
      min-width: 3rem;
    }
  }
</style>
