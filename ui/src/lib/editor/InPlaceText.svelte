<script lang="ts">
  import { pixelBox, type Box, type Matrix } from './geometry';
  import type { Node } from './model';

  interface Props {
    node: Node;
    box: Box | undefined;
    matrix: Matrix;
    oncommit: (text: string) => void;
    oncancel: () => void;
  }

  let { node, box, matrix, oncommit, oncancel }: Props = $props();

  let done = false;
  let place = $derived(box ? pixelBox(matrix, box) : null);

  function field(input: HTMLInputElement): void {
    input.focus();
    input.select();
  }

  function finish(commit: boolean, value: string): void {
    if (done) return;
    done = true;
    if (commit) oncommit(value);
    else oncancel();
  }

  function keys(e: KeyboardEvent): void {
    e.stopPropagation();
    if (e.key === 'Enter') {
      e.preventDefault();
      finish(true, (e.currentTarget as HTMLInputElement).value);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      finish(false, '');
    }
  }
</script>

{#if place}
  <input
    class="inplace"
    type="text"
    value={node.text}
    aria-label="Text of {node.name}; Enter writes it, Esc cancels"
    style="left: {place.x - 4}px; top: {place.y - 3}px; min-width: {Math.max(80, place.width + 24)}px; height: {Math.max(24, place.height + 6)}px"
    {@attach field}
    onkeydown={keys}
    onblur={(e) => finish(true, e.currentTarget.value)}
    data-testid="inplace-text"
  />
{/if}

<style>
  .inplace {
    position: absolute;
    z-index: 5;
    padding: 0 var(--space-1);
    border: 2px solid var(--text);
    font-size: var(--text-md);
    pointer-events: auto;
  }
</style>
