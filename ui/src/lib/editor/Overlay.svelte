<script lang="ts">
  import type { TagInfo } from '../types';
  import { symbolById } from '../symbols/manifest';
  import { snapped } from './create';
  import SymbolThumb from './SymbolThumb.svelte';
  import { pixelBox, through, type Box, type Matrix } from './geometry';
  import { addressLabel, bindings, key, type Node } from './model';
  import { same, type EditorStore } from './store.svelte';

  interface Props {
    store: EditorStore;
    nodes: Node[];
    boxes: Map<string, Box>;
    matrix: Matrix;
    hovered: number[] | null;
    showUnbound: boolean;
    step: number;
    tags: TagInfo[];
  }

  let { store, nodes, boxes, matrix, hovered, showUnbound, step, tags }: Props = $props();

  let kind = $derived(tags.find((t) => t.path === store.dragging)?.type === 'bool' ? 'state indicator' : 'value text');

  let symbol = $derived(store.draggingSymbol ? symbolById(store.draggingSymbol) : undefined);
  let footprint = $derived.by(() => {
    const at = store.symbolAt;
    if (!symbol || !at) return null;
    const corner = snapped({ x: at.x - symbol.size.width / 2, y: at.y - symbol.size.height / 2 }, step);
    const from = through(matrix, corner);
    const to = through(matrix, { x: corner.x + symbol.size.width, y: corner.y + symbol.size.height });
    return { left: from.x, top: from.y, width: to.x - from.x, height: to.y - from.y };
  });

  let drop = $derived(store.dropTarget && store.root ? nodes.find((n) => same(n.path, store.dropTarget)) : undefined);
  let dropCheck = $derived(drop ? store.checkOf(drop.path, store.dragging) : undefined);
  let bound = $derived(nodes.filter((n) => bindings(n).length > 0));
  let unbound = $derived(nodes.filter((n) => bindings(n).length === 0));

  function boxOf(path: number[]): Box | undefined {
    return boxes.get(key(path));
  }

  function around(box: Box | undefined): string {
    if (!box) return 'display: none';
    const b = pixelBox(matrix, box);
    return `left: ${b.x}px; top: ${b.y}px; width: ${b.width}px; height: ${b.height}px`;
  }

  function below(box: Box | undefined): string {
    if (!box) return 'display: none';
    const b = pixelBox(matrix, box);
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
  {#if hovered && !store.isSelected(hovered) && !store.offset}<span class="hover" style={around(boxOf(hovered))} data-testid="hover"></span>{/if}
  {#each store.refusals.filter((r) => r.marked) as refusal (key(refusal.target))}
    <span class="refused" style={around(boxOf(refusal.target))} data-testid="refused-outline"></span>
    <span class="badge chip refused-label" style={below(boxOf(refusal.target))} data-testid="refused-mark" data-path={key(refusal.target)}>
      <span class="badge fault solid">{refusal.diagnostics[0]?.code ?? 'refused'}</span> refused · nothing written
    </span>
  {/each}
  {#if drop && store.draggingCommand}
    <span class="drop" style={around(boxOf(drop.path))}></span>
    <span class="badge chip drop-label" style={below(boxOf(drop.path))} data-testid="drop-label">make {drop.name} {addressLabel(drop)} send {store.draggingCommand}</span>
  {:else if drop}
    <span class="drop" style={around(boxOf(drop.path))}></span>
    <span class="badge chip drop-label" style={below(boxOf(drop.path))} data-testid="drop-label">
      bind to {drop.name} {addressLabel(drop)} ·
      {#if !dropCheck}rest to check{:else if dropCheck.state === 'checking'}checking…{:else if dropCheck.state === 'fits'}fits{:else if dropCheck.state === 'refused'}<span
          class="fault-text">refused {dropCheck.diagnostics[0]?.code ?? ''}</span
        >{:else}not checked{/if}
    </span>
  {/if}
  {#if footprint && symbol}
    <span class="footprint" style="left: {footprint.left}px; top: {footprint.top}px; width: {footprint.width}px; height: {footprint.height}px" data-testid="symbol-ghost"><SymbolThumb spec={symbol} /></span>
    <span class="badge chip drop-label" style="left: {footprint.left}px; top: {footprint.top + footprint.height + 6}px" data-testid="drop-label">{symbol.name}</span>
  {/if}
  {#if store.dropAt && !drop}
    {@const at = through(matrix, snapped(store.dropAt, step))}
    <span class="ghost" style="left: {at.x}px; top: {at.y}px" data-testid="drop-ghost"></span>
    <span class="badge chip drop-label" style="left: {at.x}px; top: {at.y + 26}px" data-testid="drop-label">{store.draggingCommand ? `new button for ${store.draggingCommand}` : `new ${kind} for ${store.dragging}`} · on the grid</span>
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
  .unbound {
    outline: 1px dotted var(--line);
    outline-offset: 2px;
  }
  .hover {
    box-sizing: content-box;
    margin: -1px 0 0 -1px;
    border: 1px dashed var(--muted);
    box-shadow: 0 0 0 1px var(--surface);
  }
  .refused,
  .drop {
    outline: 2px solid var(--fault);
    outline-offset: 4px;
  }
  .drop {
    outline-color: var(--text);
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
  .ghost {
    width: 160px;
    height: 20px;
    margin: -1px 0 0 -1px;
    border: 1px dashed var(--text);
  }
  .footprint {
    border: 1px dashed var(--accent);
    background: color-mix(in srgb, var(--accent) 8%, transparent);
    opacity: 0.85;
  }
  .drop-label {
    border-color: var(--text);
    color: var(--text);
  }
</style>
