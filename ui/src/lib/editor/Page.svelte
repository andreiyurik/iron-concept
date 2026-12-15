<script lang="ts">
  import { untrack } from 'svelte';
  import Mimic from '../Mimic.svelte';
  import type { TagState } from '../types';
  import { boxOf as boxIn, pathOf as pathIn, rendered as renderedIn } from './dom';
  import { pick, through, type Box, type Matrix } from './geometry';
  import { Gestures } from './gestures';
  import { bindings, flatten, key, movable, nodeAt, viewBoxOf } from './model';
  import { describeNode, type EditorStore } from './store.svelte';
  import Overlay from './Overlay.svelte';

  interface Props {
    store: EditorStore;
    states: Record<string, TagState | null>;
    onask: (command: string, value: number | boolean) => void;
  }

  let { store, states, onask }: Props = $props();

  const TEXT_REMEASURE_MS = 1000;
  const IDENTITY: Matrix = { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 };

  let section: HTMLElement;
  let stage: HTMLDivElement;
  let sheet: HTMLDivElement;
  let room = $state.raw({ width: 0, height: 0 });
  let root = $state.raw<SVGSVGElement | null>(null);
  let boxes = $state.raw(new Map<string, Box>());
  let matrix = $state.raw<Matrix>(IDENTITY);
  let hovered = $state.raw<number[] | null>(null);
  let showUnbound = $state(false);
  const gestures = new Gestures(untrack(() => store));
  const touched = new Map<Element, string | null>();
  let renders = $state(0);

  let editing = $derived(store.mode === 'edit');
  let view = $derived(store.root ? viewBoxOf(store.root) : ([0, 0, 16, 9] as const));
  let fit = $derived(Math.min(room.width, (room.height * view[2]) / view[3]));
  let nodes = $derived(store.root ? flatten(store.root).filter((n) => n.path.length > 0) : []);
  let selected = $derived(store.selectedNode);

  export function element(): HTMLElement {
    return section;
  }

  export function focus(): void {
    sheet.focus();
  }

  const rendered = (path: number[]) => renderedIn(root, path);
  const pathOf = (target: EventTarget | null) => pathIn(root, target);
  const boxOf = (path: number[]) => boxIn(root, path);

  function measure(only = nodes): void {
    const next = new Map(only === nodes ? [] : untrack(() => boxes));
    for (const node of only) {
      const box = boxOf(node.path);
      if (box) next.set(key(node.path), box);
    }
    boxes = next;
  }

  function place(): void {
    const ctm = root?.getScreenCTM();
    if (!ctm) return;
    const r = sheet.getBoundingClientRect();
    matrix = { a: ctm.a, b: ctm.b, c: ctm.c, d: ctm.d, e: ctm.e - r.left, f: ctm.f - r.top };
  }

  function onrender(drawn: SVGSVGElement): void {
    renders++;
    touched.clear();
    root = drawn;
    measure();
    place();
  }

  $effect(() => {
    if (!editing || !root) return;
    const texts = nodes.filter((n) => (n.name === 'text' || n.name === 'tspan') && bindings(n).length > 0);
    const timer = setInterval(() => !gestures.active && !store.offset && measure(texts), TEXT_REMEASURE_MS);
    return () => clearInterval(timer);
  });

  $effect(() => {
    const observer = new ResizeObserver(() => place());
    observer.observe(sheet);
    return () => observer.disconnect();
  });

  $effect(() => {
    const observer = new ResizeObserver(([entry]) => {
      const { width, height } = entry.contentRect;
      room = { width, height };
    });
    observer.observe(stage);
    return () => observer.disconnect();
  });

  $effect(() => {
    const node = selected;
    const tag = node?.attributes['data-iron-tag'];
    if (!node || !root || store.offset) return;
    void (tag ? states[tag] : null);
    measure([node]);
  });

  function unpreview(): void {
    for (const [drawn, transform] of touched) {
      if (transform === null) drawn.removeAttribute('transform');
      else drawn.setAttribute('transform', transform);
    }
    touched.clear();
  }

  function preview(moved: typeof store.offset): void {
    const drawn = moved ? rendered(moved.path) : null;
    if (!moved || !drawn) return;
    const transform = drawn.getAttribute('transform');
    touched.set(drawn, transform);
    drawn.setAttribute('transform', `translate(${moved.dx} ${moved.dy})${transform ? ` ${transform}` : ''}`);
  }

  $effect(() => {
    const moved = store.offset;
    if (!root) return;
    unpreview();
    preview(moved);
  });

  $effect(() => {
    const patched = store.patched;
    if (!patched || !untrack(() => root)) return;
    untrack(() => {
      unpreview();
      for (const { path, attribute, value } of patched.changes) {
        const drawn = rendered(path);
        if (value === null) drawn?.removeAttribute(attribute);
        else drawn?.setAttribute(attribute, value);
      }
      const within = (path: number[]) => patched.changes.some((c) => c.path.every((at, i) => path[i] === at));
      measure(nodes.filter((n) => within(n.path)));
      preview(store.offset);
    });
  });

  function inParent(path: number[], e: PointerEvent): { x: number; y: number } | null {
    const ctm = (rendered(path)?.parentElement as SVGGraphicsElement | null)?.getScreenCTM();
    return ctm ? through(ctm.inverse(), { x: e.clientX, y: e.clientY }) : null;
  }

  function wire(target: HTMLDivElement): () => void {
    target.tabIndex = 0;
    const down = (e: PointerEvent) => {
      if (!editing || e.button !== 0) return;
      sheet.focus({ preventScroll: true });
      const path = pick(pathOf(e.target), store.selected);
      const at = path ? inParent(path, e) : null;
      const node = path && store.root ? nodeAt(store.root, path) : undefined;
      if (gestures.press(path, e.pointerId, at ?? { x: 0, y: 0 }, !!at && !!node && movable(node))) {
        e.preventDefault();
        sheet.setPointerCapture(e.pointerId);
      }
    };
    const move = (e: PointerEvent) => {
      if (!gestures.active) {
        hovered = editing ? pick(pathOf(e.target), store.selected) : null;
        return;
      }
      const at = inParent(gestures.path ?? [], e);
      if (at) gestures.move(e.pointerId, at, e.shiftKey);
    };
    const key = (e: KeyboardEvent) => {
      if (!editing || e.ctrlKey || e.metaKey || e.altKey) return;
      const handled = e.key === 'Escape' ? gestures.cancel() : gestures.arrow(e.key, e.shiftKey);
      if (!handled) return;
      e.preventDefault();
      if (e.key === 'Escape') e.stopPropagation();
    };
    const over = (e: DragEvent) => {
      if (!gestures.over(pick(pathOf(e.target), store.selected))) return;
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = 'link';
    };
    const listeners: [EventTarget, string, EventListener][] = [
      [target, 'pointerdown', down as EventListener],
      [target, 'pointermove', move as EventListener],
      [target, 'pointerup', ((e: PointerEvent) => gestures.release(e.pointerId)) as EventListener],
      [target, 'pointercancel', () => gestures.cancel()],
      [target, 'lostpointercapture', () => gestures.cancel()],
      [target, 'pointerleave', () => (hovered = null)],
      [target, 'keydown', key as EventListener],
      [target, 'dragover', over as EventListener],
      [target, 'drop', ((e: DragEvent) => (e.preventDefault(), gestures.drop())) as EventListener],
      [target, 'dragleave', ((e: DragEvent) => !(e.relatedTarget instanceof Node && target.contains(e.relatedTarget)) && gestures.leave()) as EventListener],
      [window, 'blur', () => gestures.cancel()],
    ];
    for (const [on, type, listener] of listeners) on.addEventListener(type, listener);
    return () => {
      for (const [on, type, listener] of listeners) on.removeEventListener(type, listener);
    };
  }
</script>

<section class="canvas" aria-label="Page" data-region="page" bind:this={section}>
  <header class="row">
    <h2 class="subheading">Page {view[2]} × {view[3]}</h2>
    {#if editing}
      <label class="muted"><input type="checkbox" bind:checked={showUnbound} data-testid="show-unbound" /> show unbound</label>
    {:else}
      <span class="muted">Run: the page behaves as the operator's; a command asks for confirmation.</span>
    {/if}
  </header>
  <div class="stage" bind:this={stage}>
    <div
      class="sheet"
      bind:this={sheet}
      style="aspect-ratio: {view[2]} / {view[3]}; width: {fit}px"
      role="application"
      aria-label={editing ? `Mimic page in Edit mode${selected ? `, ${describeNode(selected)} selected; arrow keys move it` : ''}` : 'Mimic page in Run mode'}
      aria-roledescription="mimic page"
      {@attach wire}
      data-testid="editor-page"
      data-renders={renders}
    >
      {#if store.text}
        <Mimic svg={store.drawing} {states} {onask} interactive={!editing} {onrender} />
      {:else if store.phase === 'loading'}
        <p class="placeholder muted">Opening {store.name}.svg</p>
      {/if}
      {#if editing && root}<Overlay {store} {nodes} {boxes} {matrix} {hovered} {showUnbound} />{/if}
    </div>
  </div>
  <footer class="row muted">
    {#if editing}
      <span><span class="key mark"></span> bound</span>
      <span><span class="key unbound"></span> unbound</span>
      <span><span class="key refused-key"></span> refused</span>
    {/if}
    <span class="source">values from the simulator, live in Edit and Run</span>
  </footer>
</section>

<style>
  .canvas {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    padding: var(--space-2) var(--space-4);
    background: var(--bg);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-4);
    min-height: 1.75rem;
  }
  .row .subheading {
    margin: 0 auto 0 0;
  }
  .row span,
  .row label {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .stage {
    display: grid;
    flex: 1;
    place-items: center;
    min-height: 0;
  }
  .sheet {
    position: relative;
    border: 1px solid var(--line);
    background: var(--surface);
    touch-action: none;
  }
  .sheet :global(.mimic svg) {
    width: 100%;
    height: auto;
    max-height: none;
  }
  .placeholder {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
  }
  .source {
    margin-left: auto;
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
    border: 1px dotted var(--line);
  }
  .refused-key {
    border: 1px dashed var(--fault);
  }
</style>
