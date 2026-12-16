<script lang="ts">
  import type { Canvas } from './canvas.svelte';
  import { position, readoutOf } from './fields';
  import { recognise } from './recognition';
  import { pixelBox, through, union, type Box, type Matrix, type Offset } from './geometry';
  import { key, number } from './model';
  import type { Operations } from './operations.svelte';
  import { CURSORS, HANDLES, lineEnds, type Handle } from './resize';
  import type { EditorStore } from './store.svelte';

  interface Props {
    store: EditorStore;
    ops: Operations;
    canvas: Canvas;
    matrix: Matrix;
  }

  let { store, ops, canvas, matrix }: Props = $props();

  let nodes = $derived(store.selectedNodes);
  let offset = $derived<Offset | null>(store.offset ? { dx: store.offset.dx, dy: store.offset.dy } : null);
  let moving = $derived(store.offset ? new Set(store.offset.paths.map(key)) : new Set<string>());
  let boxes = $derived(nodes.map((n) => ({ node: n, box: canvas.boxes.get(key(n.path)), moved: moving.has(key(n.path)) })));
  let frame = $derived(ops.preview?.box ?? union(boxes.flatMap((b) => (b.box ? [b.moved && offset ? { ...b.box, x: b.box.x + offset.dx, y: b.box.y + offset.dy } : b.box] : []))));
  let resizable = $derived(store.editable && nodes.length > 0 && !store.offset && ops.whyNoResize() === null);
  let line = $derived(nodes.length === 1 && nodes[0].name === 'line' ? lineEnds(nodes[0]) : null);
  let ends = $derived.by(() => {
    const m = line && store.measures?.toRoot(nodes[0].path);
    return line && m ? line.map((p) => through(matrix, through(m, p))) : null;
  });
  let readout = $derived.by(() => {
    if (ops.preview) return `${number(ops.preview.box.width)} × ${number(ops.preview.box.height)}`;
    if (nodes.length === 1) {
      const shown = position(nodes[0], offset ? store.inParent(nodes[0].path, offset) : null);
      const source = (shown.length === 1 && shown[0][1] === 'none') || recognise(nodes[0]) ? store.sourceBox(nodes[0].path) : null;
      if (source) return `left ${number(source.x + (offset?.dx ?? 0))}  top ${number(source.y + (offset?.dy ?? 0))}`;
      return readoutOf(shown);
    }
    if (nodes.length > 1 && offset) return `Δx ${number(offset.dx)}  Δy ${number(offset.dy)} · ${nodes.length} elements`;
    return '';
  });

  function at(box: Box | null | undefined, shift: Offset | null = null): string {
    if (!box) return 'display: none';
    const b = pixelBox(matrix, box, shift);
    return `left: ${b.x}px; top: ${b.y}px; width: ${b.width}px; height: ${b.height}px`;
  }

  function handleAt(h: Handle, box: Box): string {
    const b = pixelBox(matrix, box);
    const x = h.includes('w') ? b.x : h.includes('e') ? b.x + b.width : b.x + Math.round(b.width / 2);
    const y = h.startsWith('n') ? b.y : h.startsWith('s') ? b.y + b.height : b.y + Math.round(b.height / 2);
    return `left: ${x}px; top: ${y}px; cursor: ${CURSORS[h]}`;
  }

  function shown(h: Handle, box: Box): boolean {
    const b = pixelBox(matrix, box);
    if ((h === 'n' || h === 's') && b.width < 24) return false;
    if ((h === 'e' || h === 'w') && b.height < 24) return false;
    if (b.width === 0 && h !== 'e' && h !== 'w') return false;
    return !(b.height === 0 && h !== 'n' && h !== 's');
  }

  function guideAt(g: (typeof canvas.guides)[number]): string {
    const a = through(matrix, g.axis === 'x' ? { x: g.at, y: g.from } : { x: g.from, y: g.at });
    const b = through(matrix, g.axis === 'x' ? { x: g.at, y: g.to } : { x: g.to, y: g.at });
    return g.axis === 'x'
      ? `left: ${Math.round(a.x)}px; top: ${Math.round(a.y)}px; height: ${Math.round(b.y - a.y)}px`
      : `left: ${Math.round(a.x)}px; top: ${Math.round(a.y)}px; width: ${Math.round(b.x - a.x)}px`;
  }

  function below(box: Box | null): string {
    if (!box) return 'display: none';
    const b = pixelBox(matrix, box);
    return `left: ${b.x}px; top: ${b.y + b.height + 8}px`;
  }
</script>

<div class="layer" data-testid="selection-layer">
  {#each canvas.guides as g, i (i)}
    <span class="guide {g.axis}" style={guideAt(g)} data-testid="guide"></span>
    {#if canvas.guides.findIndex((o) => o.axis === g.axis) === i}<span class="badge chip guide-label {g.axis}" style={guideAt(g)}>{g.label}</span>{/if}
  {/each}
  {#if canvas.marquee}<span class="marquee" style={at(canvas.marquee)} data-testid="marquee"></span>{/if}
  {#if canvas.draft}
    {@const a = through(matrix, canvas.draft.from)}
    {@const b = through(matrix, canvas.draft.to)}
    {#if canvas.view.tool === 'line'}
      <svg class="draft-line" aria-hidden="true"><line x1={a.x} y1={a.y} x2={b.x} y2={b.y} /></svg>
    {:else}
      <span class="draft" class:round={canvas.view.tool === 'ellipse'} style={at(canvas.draft.box)} data-testid="draft"></span>
    {/if}
    <span class="chip readout" style="left: {Math.max(a.x, b.x) + 8}px; top: {Math.max(a.y, b.y) + 8}px">{number(canvas.draft.box.width)} × {number(canvas.draft.box.height)}</span>
  {/if}
  {#each boxes as { node, box, moved } (key(node.path))}
    <span
      class="outline"
      class:locked={store.isLocked(node.path)}
      class:several={nodes.length > 1}
      style={at(ops.preview && nodes.length === 1 ? ops.preview.box : box, moved ? offset : null)}
      data-testid="selection"
      data-path={key(node.path)}
    ></span>
  {/each}
  {#if frame && nodes.length > 1}<span class="frame" style={at(frame)} data-testid="selection-frame"></span>{/if}
  {#if resizable && frame && !line}
    {#each HANDLES.filter((h) => shown(h, frame)) as h (h)}
      <span class="handle" style={handleAt(h, frame)} data-grip={h} data-testid="handle-{h}" aria-hidden="true"></span>
    {/each}
  {/if}
  {#if resizable && ends}
    {#each ends as p, i (i)}
      <span class="handle end" style="left: {Math.round(p.x)}px; top: {Math.round(p.y)}px; cursor: crosshair" data-grip="end-{i + 1}" data-testid="handle-end-{i + 1}" aria-hidden="true"></span>
    {/each}
  {/if}
  {#if readout && frame && !store.refusals.some((r) => r.marked && nodes.some((n) => key(n.path) === key(r.target)))}
    <code class="badge chip" style={below(frame)} data-testid="readout">{readout}</code>
  {/if}
</div>

<style>
  .layer {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }
  .layer > * {
    position: absolute;
  }
  .outline,
  .frame {
    box-sizing: content-box;
    margin: -1px 0 0 -1px;
    border: 1px solid var(--text);
    box-shadow:
      0 0 0 1px var(--surface),
      inset 0 0 0 1px var(--surface);
  }
  .outline.several {
    border-style: solid;
    box-shadow: 0 0 0 1px var(--surface);
  }
  .outline.locked {
    border-style: dashed;
  }
  .frame {
    margin: -4px 0 0 -4px;
    padding: 3px;
    border-style: dashed;
    box-shadow: none;
  }
  .handle {
    width: 8px;
    height: 8px;
    margin: -4px 0 0 -4px;
    border: 1px solid var(--text);
    background: var(--surface);
    box-shadow: 0 0 0 1px var(--surface);
    pointer-events: auto;
    touch-action: none;
  }
  .handle::before {
    position: absolute;
    inset: -4px;
    content: '';
  }
  .handle.end {
    border-radius: 50%;
  }
  @media (pointer: coarse) {
    .handle {
      width: 12px;
      height: 12px;
      margin: -6px 0 0 -6px;
    }
    .handle::before {
      inset: -16px;
    }
  }
  .draft {
    border: 1px dashed var(--text);
  }
  .draft.round {
    border-radius: 50%;
  }
  .draft-line {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    overflow: visible;
    stroke: var(--text);
    stroke-dasharray: 4 3;
  }
  .marquee {
    border: 1px dashed var(--text);
    background: color-mix(in srgb, var(--text) 6%, transparent);
  }
  .guide {
    border: 0 dashed var(--muted);
  }
  .guide.x {
    border-left-width: 1px;
  }
  .guide.y {
    border-top-width: 1px;
  }
  .guide-label {
    margin: -1.4rem 0 0 0.4rem;
    background: var(--surface);
    font-weight: 600;
    letter-spacing: 0;
    width: auto !important;
    height: auto !important;
  }
  .chip {
    display: flex;
    gap: var(--space-2);
    background: var(--surface);
    font-weight: 600;
    letter-spacing: 0;
    white-space: nowrap;
  }
</style>
