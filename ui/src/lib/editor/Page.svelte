<script lang="ts">
  import { untrack } from 'svelte';
  import Mimic from '../Mimic.svelte';
  import type { TagState } from '../types';
  import type { Action } from './actions.svelte';
  import { Canvas } from './canvas.svelte';
  import type { Point } from './geometry';
  import Grid from './Grid.svelte';
  import type { ActionId } from './keys';
  import InPlaceText from './InPlaceText.svelte';
  import { bindings, nodeAt, viewBoxOf } from './model';
  import type { Operations } from './operations.svelte';
  import Overlay from './Overlay.svelte';
  import { wirePage } from './pageEvents';
  import PageToolbar from './PageToolbar.svelte';
  import SelectionLayer from './SelectionLayer.svelte';
  import { describeNode, type EditorStore } from './store.svelte';
  import type { ViewState } from './view.svelte';

  interface Props {
    store: EditorStore;
    ops: Operations;
    view: ViewState;
    actions: Map<ActionId, Action>;
    states: Record<string, TagState | null>;
    onask: (command: string, value: number | boolean) => void;
    onmenu: (client: Point) => void;
  }

  let { store, ops, view, actions, states, onask, onmenu }: Props = $props();

  const TEXT_REMEASURE_MS = 1000;
  const canvas = new Canvas(
    untrack(() => store),
    untrack(() => ops),
    untrack(() => view),
    (client) => onmenu(client),
  );

  let section: HTMLElement;
  let stage: HTMLDivElement;
  let showUnbound = $state(false);

  let editing = $derived(store.mode === 'edit');
  let box = $derived(store.root ? viewBoxOf(store.root) : ([0, 0, 16, 9] as const));
  let current = $derived(view.current);
  let matrix = $derived({ a: current.scale, b: 0, c: 0, d: current.scale, e: -view.page.x * current.scale, f: -view.page.y * current.scale });

  $effect(() => {
    const page = { x: box[0], y: box[1], width: box[2], height: box[3] };
    untrack(() => view.setPage(page));
  });

  export function element(): HTMLElement {
    return section;
  }

  export function focus(): void {
    stage.focus();
  }

  $effect(() => {
    const observer = new ResizeObserver(([entry]) => view.setRoom({ width: entry.contentRect.width, height: entry.contentRect.height }));
    observer.observe(stage);
    canvas.stage = stage;
    return () => observer.disconnect();
  });

  $effect(() => {
    if (!editing || !canvas.root) return;
    const timer = setInterval(() => {
      if (canvas.pointer.active || store.offset || ops.preview) return;
      canvas.measure(canvas.nodes.filter((n) => (n.name === 'text' || n.name === 'tspan') && bindings(n).length > 0));
    }, TEXT_REMEASURE_MS);
    return () => clearInterval(timer);
  });

  $effect(() => {
    void store.hidden;
    if (!canvas.root) return;
    untrack(() => {
      canvas.applyHidden();
      canvas.measure();
    });
  });

  $effect(() => {
    void store.offset;
    void ops.preview;
    if (canvas.root) untrack(() => canvas.preview());
  });

  $effect(() => {
    const patched = store.patched;
    if (patched && untrack(() => canvas.root)) untrack(() => canvas.patch(patched.changes));
  });

</script>

<section class="canvas" aria-label="Page" data-region="page" bind:this={section}>
  <PageToolbar {store} {ops} {view} {actions} {box} />
  <div
    class="stage"
    bind:this={stage}
    role="application"
    aria-label={editing ? `Mimic page in Edit mode${store.selectedNode ? `, ${describeNode(store.selectedNode)} selected; arrow keys move it` : store.selection.length > 1 ? `, ${store.selection.length} elements selected; arrow keys move them` : ''}` : 'Mimic page in Run mode'}
    aria-roledescription="mimic page"
    {@attach (target) => wirePage({ stage: target, canvas, store, ops, view })}
    data-testid="editor-page"
    data-renders={canvas.renders}
    data-zoom={current.scale}
  >
    <div class="sheet" style="width: {box[2] * current.scale}px; height: {box[3] * current.scale}px; transform: translate({current.x}px, {current.y}px)" data-testid="editor-sheet">
      {#if editing && view.grid}<Grid {view} {box} scale={current.scale} />{/if}
      {#if editing && store.root && store.root.children.every((c) => c.name === 'title' || c.name === 'desc')}
        <p class="page-hint" data-testid="page-hint">Drag a tag here for a finished, bound element · or Insert a text, a shape, a line</p>
      {/if}
      {#if store.text}
        <Mimic svg={store.drawing} {states} {onask} interactive={!editing} onrender={(svg) => canvas.rendered(svg)} />
      {:else if store.phase === 'loading'}
        <p class="placeholder muted">Opening {store.name}.svg</p>
      {/if}
      {#if editing && canvas.root}
        <Overlay {store} nodes={canvas.nodes} boxes={canvas.boxes} {matrix} hovered={canvas.hovered} {showUnbound} step={view.nudgeStep} tags={ops.bindings.catalog.tags()} />
        <SelectionLayer {store} {ops} {canvas} {matrix} />
        {#if canvas.editingText && store.root}
          {@const path = canvas.editingText}
          {@const node = nodeAt(store.root, path)}
          {#if node}
            <InPlaceText
              {node}
              box={canvas.boxes.get(path.join('/'))}
              {matrix}
              oncommit={(text) => {
                const at = [...path];
                const before = node.text;
                canvas.editingText = null;
                if (text !== before) void ops.bindings.setText(at, text);
                stage.focus();
              }}
              oncancel={() => {
                canvas.editingText = null;
                stage.focus();
              }}
            />
          {/if}
        {/if}
      {/if}
    </div>
  </div>
  <footer class="row muted">
    {#if editing}
      <span><span class="key mark"></span> bound</span>
      <button type="button" class="legend-toggle" aria-pressed={showUnbound} onclick={() => (showUnbound = !showUnbound)} title="{showUnbound ? 'Stop outlining' : 'Outline'} the elements that are bound to nothing" data-testid="show-unbound">
        <span class="key unbound"></span> unbound · {showUnbound ? 'outlined' : 'not outlined'}
      </button>
      <span><span class="key refused-key"></span> refused</span>
      <span class="hint">Shift: one axis, proportion · Alt: from the centre · Ctrl: no snapping · Space-drag: pan · Ctrl+wheel: zoom</span>
    {/if}
  </footer>
</section>

<style>
  .canvas {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    background: var(--bg);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-4);
    min-height: 1.75rem;
    padding: var(--space-1) var(--space-4) var(--space-2);
  }
  .row span {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .stage {
    position: relative;
    user-select: none;
    -webkit-user-select: none;
    flex: 1;
    min-height: 0;
    overflow: hidden;
    outline-offset: -2px;
    touch-action: none;
  }
  .sheet {
    position: absolute;
    top: 0;
    left: 0;
    background: var(--surface);
    box-shadow: 0 0 0 1px var(--line);
    transform-origin: 0 0;
  }
  .sheet :global(.mimic) {
    position: relative;
    overflow: visible;
  }
  .sheet :global(.mimic svg) {
    width: 100%;
    height: auto;
    max-height: none;
    overflow: visible;
  }
  .sheet :global(.mimic .iron-editor-hidden) {
    display: none !important;
  }
  .placeholder {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
  }
  .hint {
    font-size: var(--text-xs);
  }
  .legend-toggle {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    min-height: 0;
    padding: 0 var(--space-2);
    border: 1px solid var(--line);
    background: transparent;
    color: var(--muted);
    font-size: var(--text-xs);
  }
  .legend-toggle[aria-pressed='true'] {
    border-color: var(--muted);
    color: var(--text);
  }
  .page-hint {
    position: absolute;
    inset: 0;
    z-index: 1;
    display: grid;
    place-items: center;
    padding: var(--space-4);
    color: var(--muted);
    font-size: var(--text-md);
    text-align: center;
    pointer-events: none;
  }
  .key {
    width: 9px;
    height: 9px;
  }
  .mark {
    border: 1px solid var(--muted);
    background: linear-gradient(var(--muted), var(--muted)) center / 3px 3px no-repeat;
  }
  .unbound {
    border: 1px dotted var(--muted);
  }
  .refused-key {
    border: 1px dashed var(--fault);
  }
</style>
