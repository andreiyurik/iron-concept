<script lang="ts">
  import { pixelBox, type Box, type Matrix } from './geometry';
  import { addressLabel, bindings, key, position, type Node, type Offset } from './model';
  import { same, type EditorStore } from './store.svelte';

  interface Props {
    store: EditorStore;
    nodes: Node[];
    boxes: Map<string, Box>;
    matrix: Matrix;
    hovered: number[] | null;
    showUnbound: boolean;
  }

  let { store, nodes, boxes, matrix, hovered, showUnbound }: Props = $props();

  let selected = $derived(store.selectedNode);
  let offset = $derived(store.offset && selected && same(store.offset.path, selected.path) ? store.offset : null);
  let drop = $derived(store.dropTarget && store.root ? nodes.find((n) => same(n.path, store.dropTarget)) : undefined);
  let dropCheck = $derived(drop ? store.checkOf(drop.path, store.dragging) : undefined);
  let bound = $derived(nodes.filter((n) => bindings(n).length > 0));
  let unbound = $derived(nodes.filter((n) => bindings(n).length === 0));

  function boxOf(path: number[]): Box | undefined {
    return boxes.get(key(path));
  }

  function around(box: Box | undefined, moved: Offset | null = null): string {
    if (!box) return 'display: none';
    const b = pixelBox(matrix, box, moved);
    return `left: ${b.x}px; top: ${b.y}px; width: ${b.width}px; height: ${b.height}px`;
  }

  function below(box: Box | undefined, moved: Offset | null = null): string {
    if (!box) return 'display: none';
    const b = pixelBox(matrix, box, moved);
    return `left: ${b.x}px; top: ${b.y + b.height + 6}px`;
  }

  function beside(box: Box | undefined): string {
    if (!box || (box.width === 0 && box.height === 0)) return 'display: none';
    const b = pixelBox(matrix, box);
    return `left: ${b.x - 15}px; top: ${b.y + b.height / 2 - 5}px`;
  }
</script>

<div class="overlay" data-testid="editor-overlay">
  {#if showUnbound}
    {#each unbound as node (key(node.path))}<span class="unbound" style={around(boxOf(node.path))}></span>{/each}
  {/if}
  {#each bound as node (key(node.path))}<span class="mark" style={beside(boxOf(node.path))} data-mark={key(node.path)}></span>{/each}
  {#if hovered && !same(hovered, store.selected)}<span class="hover" style={around(boxOf(hovered))}></span>{/if}
  {#each store.refusals.filter((r) => r.marked) as refusal (key(refusal.target))}
    <span class="refused" style={around(boxOf(refusal.target))}></span>
    <span class="badge chip refused-label" style={below(boxOf(refusal.target))} data-testid="refused-mark" data-path={key(refusal.target)}>
      <span class="badge fault solid">{refusal.diagnostics[0]?.code ?? 'refused'}</span> refused · nothing written
    </span>
  {/each}
  {#if selected}
    <span class="selection" style={around(boxOf(selected.path), offset)} data-testid="selection" data-path={key(selected.path)}></span>
    {#if !store.refusals.some((r) => r.marked && same(r.target, selected.path))}
      <code class="badge chip" style={below(boxOf(selected.path), offset)} data-testid="readout">
        {position(selected, offset).map(([n, v]) => `${n} ${v}`).join('  ')}
      </code>
    {/if}
  {/if}
  {#if drop}
    <span class="drop" style={around(boxOf(drop.path))}></span>
    <span class="badge chip drop-label" style={below(boxOf(drop.path))} data-testid="drop-label">
      bind to {drop.name} {addressLabel(drop)} ·
      {#if !dropCheck}rest to check{:else if dropCheck.state === 'checking'}checking…{:else if dropCheck.state === 'fits'}fits{:else if dropCheck.state === 'refused'}<span
          class="fault-text">refused {dropCheck.diagnostics[0]?.code ?? ''}</span
        >{:else}not checked{/if}
    </span>
  {/if}
</div>

<style>
  .overlay {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }
  .overlay > * {
    position: absolute;
  }
  .mark {
    width: 9px;
    height: 9px;
    border: 1px solid var(--muted);
    background:
      linear-gradient(var(--muted), var(--muted)) center / 3px 3px no-repeat,
      var(--surface);
  }
  .unbound,
  .hover,
  .selection {
    outline: 1px dotted var(--line);
    outline-offset: 2px;
  }
  .hover {
    outline: 1px dashed var(--muted);
  }
  .selection {
    outline: 1px solid var(--text);
    outline-offset: 3px;
  }
  .refused,
  .drop {
    outline: 2px dashed var(--fault);
    outline-offset: 4px;
  }
  .drop {
    outline: 2px solid var(--text);
  }
  .chip {
    display: flex;
    gap: var(--space-2);
    background: var(--surface);
    font-weight: 600;
    letter-spacing: 0;
  }
  .refused-label {
    border-color: var(--fault);
    color: var(--fault);
  }
  .drop-label {
    border-color: var(--text);
    color: var(--text);
  }
</style>
