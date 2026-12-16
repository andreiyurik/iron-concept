<script lang="ts">
  import IconButton from '../kit/IconButton.svelte';
  import { SHAPES, type Shape } from './create';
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
  <IconButton icon="select" label="Select" shortcut="Esc" pressed={view.tool === null} testid="tool-select" onclick={() => (view.tool = null)} />
  {#each SHAPES as shape (shape)}
    <IconButton
      icon={shape}
      label="Insert {NAMES[shape].toLowerCase()}"
      hint="{NAMES[shape]}: click, then {shape === 'text' ? 'click' : 'drag'} on the page. Enter inserts one in the middle."
      pressed={view.tool === shape}
      unavailable={!store.editable}
      testid="insert-{shape}"
      onclick={(e) => press(shape, e)}
    />
  {/each}
</div>

<style>
  .group {
    display: flex;
    align-items: center;
    gap: var(--space-0);
  }
</style>
