<script lang="ts">
  import { untrack } from 'svelte';
  import Mimic from '../Mimic.svelte';
  import type { TagState } from '../types';
  import { addressLabel, bindings, flatten, key, movable, nodeAt, position, viewBoxOf, type Node } from './model';
  import { describeNode, same, type EditorStore } from './store.svelte';

  interface Box {
    x: number;
    y: number;
    width: number;
    height: number;
  }

  interface Gesture {
    path: number[];
    pointer: number;
    start: DOMPoint;
    inverse: DOMMatrix;
    base: { dx: number; dy: number };
    moved: boolean;
  }

  interface Props {
    store: EditorStore;
    states: Record<string, TagState | null>;
    onask: (command: string, value: number | boolean) => void;
  }

  let { store, states, onask }: Props = $props();

  let sheet: HTMLDivElement;
  let root = $state.raw<SVGSVGElement | null>(null);
  let boxes = $state.raw(new Map<string, Box>());
  let frame = $state.raw({ scale: 1, left: 0, top: 0 });
  let hovered = $state.raw<number[] | null>(null);
  let showUnbound = $state(false);
  let gesture: Gesture | null = null;
  const touched = new Map<Element, string | null>();

  let editing = $derived(store.mode === 'edit');
  let view = $derived(store.root ? viewBoxOf(store.root) : ([0, 0, 16, 9] as const));
  let nodes = $derived(store.root ? flatten(store.root).filter((n) => n.path.length > 0) : []);
  let selected = $derived(store.selectedNode);
  let offset = $derived(store.offset && selected && same(store.offset.path, selected.path) ? store.offset : null);
  let drop = $derived(store.dropTarget && store.root ? nodeAt(store.root, store.dropTarget) : undefined);
  let dropCheck = $derived(drop ? store.checkOf(drop.path, store.dragging) : undefined);

  function rendered(path: number[]): SVGGraphicsElement | null {
    let element: Element | null = root;
    for (const i of path) element = element?.children[i] ?? null;
    return element as SVGGraphicsElement | null;
  }

  function pathOf(element: Element): number[] | null {
    const path: number[] = [];
    let at = element;
    while (at !== root) {
      const parent = at.parentElement;
      if (!parent) return null;
      path.unshift([...parent.children].indexOf(at));
      at = parent;
    }
    return path;
  }

  function boxOf(element: SVGGraphicsElement | null): Box | null {
    if (!root || !element || typeof element.getBBox !== 'function') return null;
    try {
      const b = element.getBBox();
      const toRoot = root.getScreenCTM()?.inverse().multiply(element.getScreenCTM() ?? new DOMMatrix());
      if (!toRoot) return null;
      const corners = [
        [b.x, b.y],
        [b.x + b.width, b.y],
        [b.x, b.y + b.height],
        [b.x + b.width, b.y + b.height],
      ].map(([x, y]) => new DOMPoint(x, y).matrixTransform(toRoot));
      const xs = corners.map((p) => p.x);
      const ys = corners.map((p) => p.y);
      return { x: Math.min(...xs), y: Math.min(...ys), width: Math.max(...xs) - Math.min(...xs), height: Math.max(...ys) - Math.min(...ys) };
    } catch {
      return null;
    }
  }

  function measure(): void {
    const found = new Map<string, Box>();
    for (const node of nodes) {
      const box = boxOf(rendered(node.path));
      if (box) found.set(key(node.path), box);
    }
    boxes = found;
  }

  function place(): void {
    const ctm = root?.getScreenCTM();
    if (!ctm) return;
    const r = sheet.getBoundingClientRect();
    frame = { scale: ctm.a, left: ctm.e - r.left, top: ctm.f - r.top };
  }

  function onrender(drawn: SVGSVGElement): void {
    touched.clear();
    root = drawn;
    measure();
    place();
  }

  const TEXT_REMEASURE_MS = 1000;

  $effect(() => {
    if (!editing || !root) return;
    const texts = nodes.filter((n) => (n.name === 'text' || n.name === 'tspan') && bindings(n).length > 0);
    const timer = setInterval(() => {
      if (gesture || store.offset) return;
      const next = new Map(untrack(() => boxes));
      for (const node of texts) {
        const box = boxOf(rendered(node.path));
        if (box) next.set(key(node.path), box);
      }
      boxes = next;
    }, TEXT_REMEASURE_MS);
    return () => clearInterval(timer);
  });

  $effect(() => {
    const observer = new ResizeObserver(() => place());
    observer.observe(sheet);
    return () => observer.disconnect();
  });

  $effect(() => {
    const node = selected;
    const path = node?.attributes['data-iron-tag'];
    if (!node || !root || offset) return;
    void (path ? states[path] : null);
    const box = boxOf(rendered(node.path));
    if (box) boxes = new Map(untrack(() => boxes)).set(key(node.path), box);
  });

  $effect(() => {
    const moved = store.offset;
    if (!root) return;
    for (const [element, transform] of touched) {
      if (transform === null) element.removeAttribute('transform');
      else element.setAttribute('transform', transform);
    }
    touched.clear();
    const element = moved ? rendered(moved.path) : null;
    if (!moved || !element) return;
    const transform = element.getAttribute('transform');
    touched.set(element, transform);
    element.setAttribute('transform', `translate(${moved.dx} ${moved.dy})${transform ? ` ${transform}` : ''}`);
  });

  function pick(target: EventTarget | null): number[] | null {
    if (!root || !(target instanceof Element) || target === root || !root.contains(target)) return null;
    const path = pathOf(target);
    if (!path || path.length === 0) return null;
    const chosen = store.selected;
    if (chosen && chosen.length > 0 && chosen.length <= path.length && chosen.every((v, i) => path[i] === v)) return chosen;
    return path.slice(0, 1);
  }

  function down(e: PointerEvent): void {
    if (!editing || e.button !== 0) return;
    sheet.focus({ preventScroll: true });
    const path = pick(e.target);
    if (!path) {
      store.deselect();
      return;
    }
    store.select(path);
    const node = store.root ? nodeAt(store.root, path) : undefined;
    const parent = rendered(path)?.parentElement as SVGGraphicsElement | null | undefined;
    const ctm = parent?.getScreenCTM();
    if (!node || !movable(node) || !store.editable || !ctm) return;
    e.preventDefault();
    sheet.setPointerCapture(e.pointerId);
    const inverse = ctm.inverse();
    const base = store.offset && same(store.offset.path, path) ? { dx: store.offset.dx, dy: store.offset.dy } : { dx: 0, dy: 0 };
    gesture = { path, pointer: e.pointerId, start: new DOMPoint(e.clientX, e.clientY).matrixTransform(inverse), inverse, base, moved: false };
  }

  function move(e: PointerEvent): void {
    if (!gesture) {
      hovered = editing ? pick(e.target) : null;
      return;
    }
    if (e.pointerId !== gesture.pointer) return;
    const at = new DOMPoint(e.clientX, e.clientY).matrixTransform(gesture.inverse);
    let dx = Math.round(at.x - gesture.start.x);
    let dy = Math.round(at.y - gesture.start.y);
    if (e.shiftKey) {
      if (Math.abs(dx) > Math.abs(dy)) dy = 0;
      else dx = 0;
    }
    gesture.moved ||= dx !== 0 || dy !== 0;
    store.drag(gesture.path, gesture.base.dx + dx, gesture.base.dy + dy);
  }

  function up(e: PointerEvent): void {
    if (!gesture || e.pointerId !== gesture.pointer) return;
    const moved = gesture.moved;
    gesture = null;
    if (moved) void store.commitMove();
  }

  function cancel(): void {
    if (!gesture) return;
    store.drag(gesture.path, gesture.base.dx, gesture.base.dy);
    gesture = null;
  }

  function nudge(e: KeyboardEvent): void {
    const step = e.shiftKey ? 10 : 1;
    const by: Record<string, [number, number]> = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] };
    const d = by[e.key];
    if (!d || !editing || !store.selected || e.ctrlKey || e.metaKey || e.altKey) return;
    e.preventDefault();
    store.nudge(d[0], d[1]);
  }

  function over(e: DragEvent): void {
    const tag = store.dragging;
    if (!tag || !store.editable) return;
    const path = pick(e.target);
    if (!same(path, store.dropTarget)) {
      store.dropTarget = path;
      if (path) void store.check(path, tag);
    }
    if (!path) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'link';
  }

  function dropped(e: DragEvent): void {
    e.preventDefault();
    const tag = store.dragging;
    const path = store.dropTarget;
    store.dropTarget = null;
    store.dragging = null;
    if (!tag || !path) return;
    store.select(path);
    void store.bind(path, tag);
  }

  function left(e: DragEvent): void {
    if (!(e.relatedTarget instanceof globalThis.Node) || !sheet.contains(e.relatedTarget)) store.dropTarget = null;
  }

  function gestures(element: HTMLDivElement): () => void {
    element.tabIndex = 0;
    const blockClick = (e: MouseEvent) => {
      if (!editing) return;
      e.stopPropagation();
      e.preventDefault();
    };
    const leave = () => (hovered = null);
    const listeners: [string, EventListener, boolean][] = [
      ['pointerdown', down as EventListener, false],
      ['pointermove', move as EventListener, false],
      ['pointerup', up as EventListener, false],
      ['pointercancel', cancel, false],
      ['pointerleave', leave, false],
      ['click', blockClick as EventListener, true],
      ['keydown', nudge as EventListener, false],
      ['dragover', over as EventListener, false],
      ['drop', dropped as EventListener, false],
      ['dragleave', left as EventListener, false],
    ];
    for (const [type, listener, capture] of listeners) element.addEventListener(type, listener, capture);
    return () => {
      for (const [type, listener, capture] of listeners) element.removeEventListener(type, listener, capture);
    };
  }

  function at(box: Box | undefined, moved: { dx: number; dy: number } | null = null): string {
    if (!box) return 'display: none';
    const { scale, left, top } = frame;
    const x = left + (box.x + (moved?.dx ?? 0)) * scale;
    const y = top + (box.y + (moved?.dy ?? 0)) * scale;
    return `left: ${x}px; top: ${y}px; width: ${box.width * scale}px; height: ${box.height * scale}px`;
  }

  function below(box: Box | undefined, moved: { dx: number; dy: number } | null = null): string {
    if (!box) return 'display: none';
    const { scale, left, top } = frame;
    return `left: ${left + (box.x + (moved?.dx ?? 0)) * scale}px; top: ${top + (box.y + box.height + (moved?.dy ?? 0)) * scale + 6}px`;
  }

  function corner(box: Box | undefined): string {
    if (!box || (box.width === 0 && box.height === 0)) return 'display: none';
    const { scale, left, top } = frame;
    return `left: ${left + box.x * scale - 15}px; top: ${top + (box.y + box.height / 2) * scale - 5}px`;
  }

  function bound(node: Node): boolean {
    return bindings(node).length > 0;
  }
</script>

<section class="canvas" aria-label="Page" data-region="page">
  <header class="head">
    <h2 class="label">Page {view[2]} × {view[3]}</h2>
    {#if editing}
      <label class="unbound-toggle"><input type="checkbox" bind:checked={showUnbound} data-testid="show-unbound" /> show unbound</label>
    {:else}
      <span class="muted">Run: the page behaves as the operator's; a command asks for confirmation.</span>
    {/if}
  </header>
  <div class="stage">
    <div
      class="sheet"
      class:editing
      bind:this={sheet}
      style="aspect-ratio: {view[2]} / {view[3]}; --ratio: {view[2] / view[3]}"
      role="application"
      aria-label={editing
        ? `Mimic page in Edit mode${selected ? `, ${describeNode(selected)} selected; arrow keys move it` : ''}`
        : 'Mimic page in Run mode'}
      aria-roledescription="mimic page"
      {@attach gestures}
      data-focus
      data-testid="editor-page"
    >
      {#if store.text}
        <Mimic svg={store.text} {states} {onask} interactive={!editing} {onrender} />
      {:else if store.phase === 'loading'}
        <p class="placeholder muted">Opening {store.name}.svg</p>
      {/if}
      {#if editing && root}
        <div class="overlay" data-testid="editor-overlay">
          {#if showUnbound}
            {#each nodes.filter((n) => !bound(n)) as node (key(node.path))}
              <span class="unbound" style={at(boxes.get(key(node.path)))}></span>
            {/each}
          {/if}
          {#each nodes.filter(bound) as node (key(node.path))}
            <span class="mark" style={corner(boxes.get(key(node.path)))} data-mark={key(node.path)}></span>
          {/each}
          {#if hovered && !same(hovered, store.selected)}
            <span class="hover" style={at(boxes.get(key(hovered)))}></span>
          {/if}
          {#each store.refusals.filter((r) => r.marked) as refusal (key(refusal.target))}
            {@const box = boxes.get(key(refusal.target))}
            <span class="refused" style={at(box)}></span>
            <span class="tag refused-label" style={below(box)} data-testid="refused-mark" data-path={key(refusal.target)}>
              <span class="badge fault solid">{refusal.diagnostics[0]?.code ?? 'refused'}</span> refused · nothing written
            </span>
          {/each}
          {#if selected}
            {@const box = boxes.get(key(selected.path))}
            <span class="selection" style={at(box, offset)} data-testid="selection" data-path={key(selected.path)}></span>
            {#if !store.refusals.some((r) => r.marked && same(r.target, selected.path))}
              <span class="tag readout" style={below(box, offset)} data-testid="readout">
                {position(selected, offset).map(([n, v]) => `${n} ${v}`).join('  ')}
              </span>
            {/if}
          {/if}
          {#if drop}
            {@const box = boxes.get(key(drop.path))}
            <span class="drop" style={at(box)}></span>
            <span class="tag drop-label" style={below(box)} data-testid="drop-label">
              bind to {drop.name} {addressLabel(drop)} ·
              {#if !dropCheck || dropCheck.state === 'checking'}checking…{:else if dropCheck.state === 'fits'}fits{:else if dropCheck.state === 'refused'}<span
                  class="fault-text">refused {dropCheck.diagnostics[0]?.code ?? ''}</span
                >{:else}not checked{/if}
            </span>
          {/if}
        </div>
      {/if}
    </div>
  </div>
  <footer class="legend muted">
    {#if editing}
      <span><span class="key mark-key"></span> bound</span>
      <span><span class="key unbound-key"></span> unbound</span>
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
    padding: var(--space-3) var(--space-4);
    background: var(--bg);
  }
  .head,
  .legend {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-5);
    min-height: 1.75rem;
  }
  .label {
    margin-right: auto;
    color: var(--muted);
    font-size: var(--text-xs);
    font-weight: 700;
    letter-spacing: 0.06em;
    text-transform: uppercase;
  }
  .unbound-toggle {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--muted);
    font-size: var(--text-sm);
  }
  .unbound-toggle input {
    min-height: 0;
    margin: 0;
  }
  .stage {
    display: grid;
    flex: 1;
    place-items: start center;
    min-height: 0;
    padding: var(--space-3) 0;
    container-type: size;
  }
  .sheet {
    position: relative;
    width: min(100cqw, calc(100cqh * var(--ratio)));
    border: 1px solid var(--line);
    background: var(--surface);
    touch-action: none;
  }
  .sheet.editing {
    cursor: default;
  }
  .sheet:focus-visible {
    outline: 2px solid var(--text);
    outline-offset: 2px;
  }
  .sheet :global(.mimic) {
    overflow: visible;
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
  .overlay {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }
  .overlay > span {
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
    outline: 1px dashed var(--muted);
    outline-offset: 2px;
  }
  .selection {
    outline: 1px solid var(--text);
    outline-offset: 3px;
  }
  .refused {
    outline: 2px dashed var(--fault);
    outline-offset: 4px;
  }
  .drop {
    outline: 2px solid var(--text);
    outline-offset: 4px;
  }
  .tag {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: 0.05rem var(--space-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--surface);
    color: var(--muted);
    font-size: var(--text-xs);
    white-space: nowrap;
  }
  .readout {
    font-family: var(--font-mono);
  }
  .refused-label {
    border-color: var(--fault);
    color: var(--fault);
    font-weight: 600;
  }
  .drop-label {
    border-color: var(--text);
    color: var(--text);
  }
  .legend {
    gap: var(--space-2) var(--space-4);
    font-size: var(--text-sm);
  }
  .legend > span {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .source {
    margin-left: auto;
  }
  .key {
    display: inline-block;
    width: 9px;
    height: 9px;
  }
  .mark-key {
    border: 1px solid var(--muted);
    background: linear-gradient(var(--muted), var(--muted)) center / 3px 3px no-repeat;
  }
  .unbound-key {
    border: 1px dotted var(--line);
  }
  .refused-key {
    border: 1px dashed var(--fault);
  }
</style>
