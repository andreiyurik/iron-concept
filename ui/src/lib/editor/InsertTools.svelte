<script lang="ts">
  import { SHAPES, type Shape } from './create';
  import Icon from './Icon.svelte';
  import type { Operations } from './operations.svelte';
  import type { EditorStore } from './store.svelte';
  import type { ViewState } from './view.svelte';

  let { store, ops, view }: { store: EditorStore; ops: Operations; view: ViewState } = $props();

  const NAMES: Record<Shape, string> = { text: 'Text', rect: 'Rectangle', ellipse: 'Ellipse', line: 'Line' };

  function press(shape: Shape, e: MouseEvent): void {
    if (!store.editable) {
      store.refusedWhy();
      return;
    }
    if (e.detail === 0) {
      view.tool = null;
      void ops.create.shape(shape, null);
      return;
    }
    view.tool = view.tool === shape ? null : shape;
  }
</script>

<div class="group" role="group" aria-label="Insert" data-testid="insert-tools">
  <span class="label muted" aria-hidden="true">Insert</span>
  {#each SHAPES as shape (shape)}
    <button
      type="button"
      class="tool"
      aria-pressed={view.tool === shape}
      aria-label="Insert {NAMES[shape].toLowerCase()}"
      title="{NAMES[shape]}: click, then {shape === 'text' ? 'click' : 'drag'} on the page, on the grid; Enter inserts one in the middle; Esc cancels"
      aria-disabled={!store.editable}
      onclick={(e) => press(shape, e)}
      data-testid="insert-{shape}"><Icon name={shape} /></button
    >
  {/each}
  {#if view.tool}<span class="armed" role="status" data-testid="insert-armed">{view.tool === 'text' ? 'click' : 'drag'} on the page · Esc cancels</span>{/if}
</div>

<style>
  .group {
    display: flex;
    align-items: center;
    gap: 1px;
  }
  .label {
    margin-right: var(--space-1);
    font-size: var(--text-xs);
  }
  .tool {
    display: grid;
    place-items: center;
    width: 1.75rem;
    min-height: 1.75rem;
    padding: 0;
    border-color: transparent;
    background: transparent;
  }
  .tool[aria-pressed='true'] {
    border-color: var(--text);
    background: var(--surface-2);
  }
  .tool[aria-disabled='true'] {
    opacity: 0.55;
  }
  .armed {
    margin-left: var(--space-2);
    font-size: var(--text-xs);
  }
  @media (pointer: coarse) {
    .tool {
      width: 44px;
      min-height: 44px;
    }
  }
</style>
