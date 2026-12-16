import type { Canvas } from './canvas.svelte';
import type { Point } from './geometry';
import { symbolById } from '../symbols/manifest';
import type { Operations } from './operations.svelte';
import type { Grip } from './pointer';
import type { Handle } from './resize';
import type { EditorStore } from './store.svelte';
import type { ViewState } from './view.svelte';

const PAN_KEY_PX = 40;

export interface PageParts {
  stage: HTMLElement;
  canvas: Canvas;
  store: EditorStore;
  ops: Operations;
  view: ViewState;
}

function point(e: { clientX: number; clientY: number }): Point {
  return { x: e.clientX, y: e.clientY };
}

function grip(target: EventTarget | null): Grip | null {
  const handle = target instanceof Element ? target.closest<HTMLElement>('[data-grip]') : null;
  const value = handle?.dataset.grip;
  if (!value) return null;
  return value === 'end-1' || value === 'end-2' ? { kind: 'end', end: value === 'end-1' ? 1 : 2 } : { kind: 'box', handle: value as Handle };
}

function arrow(e: KeyboardEvent, { canvas, store, ops, view }: PageParts): void {
  const [dx, dy] = ({ ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] } as Record<string, [number, number]>)[e.key] ?? [0, 0];
  e.preventDefault();
  if (store.selection.length === 0) {
    const by = PAN_KEY_PX * (e.shiftKey ? 5 : 1);
    view.pan(-dx * by, -dy * by);
    return;
  }
  if (canvas.pointer.active) return;
  const by = view.nudgeStep * (e.shiftKey ? 10 : 1);
  if (e.altKey) ops.resizeByKey(dx * by, dy * by);
  else store.nudge(dx * by, dy * by);
}

export function wirePage(parts: PageParts): () => void {
  const { stage, canvas, store, view, ops } = parts;
  const editing = () => store.mode === 'edit';
  const track = () => (stage.style.cursor = canvas.cursor());
  const down = (e: PointerEvent) => {
    if (canvas.finger(e, 'down')) return;
    if (!editing() && e.button !== 1 && !view.spaceHeld) return;
    stage.focus({ preventScroll: true, focusVisible: false });
    const press = { pointerId: e.pointerId, client: point(e), button: e.button, shift: e.shiftKey, free: e.ctrlKey || e.metaKey, alt: e.altKey, touch: e.pointerType === 'touch' };
    if (canvas.pointer.down(press, grip(e.target))) {
      e.preventDefault();
      stage.setPointerCapture(e.pointerId);
    }
    track();
  };
  const move = (e: PointerEvent) => {
    store.pointerAt = canvas.toPage(point(e));
    if (canvas.finger(e, 'move')) return;
    if (!canvas.pointer.active) canvas.hovered = editing() ? canvas.pickAt(point(e)) : null;
    else canvas.pointer.move(e.pointerId, point(e), e.shiftKey, e.ctrlKey || e.metaKey, e.altKey);
    track();
  };
  const up = (e: PointerEvent) => {
    canvas.finger(e, 'up');
    canvas.pointer.up(e.pointerId);
    track();
  };
  const cancel = (e: PointerEvent) => {
    canvas.finger(e, 'up');
    canvas.pointer.cancel();
  };
  const keydown = (e: KeyboardEvent) => {
    if (e.key === ' ' && !e.repeat) view.spaceHeld = true;
    if (e.key === ' ') e.preventDefault();
    if (e.key === 'Escape' && (canvas.pointer.cancel() || view.tool !== null)) {
      view.tool = null;
      e.preventDefault();
      e.stopPropagation();
    } else if (e.key.startsWith('Arrow') && !e.ctrlKey && !e.metaKey && editing()) arrow(e, parts);
    track();
  };
  const keyup = (e: KeyboardEvent) => {
    if (e.key === ' ') view.spaceHeld = false;
    track();
  };
  const over = (e: DragEvent) => {
    if (store.draggingSymbol) {
      if (!store.editable) return;
      store.symbolAt = canvas.toPage(point(e));
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
      return;
    }
    const picked = canvas.pickAt(point(e));
    if (!canvas.drop.over(picked, picked ? null : canvas.toPage(point(e)))) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'link';
  };
  const double = (e: MouseEvent) => {
    if (editing() && canvas.editTextAt(point(e))) e.preventDefault();
  };
  const menu = (e: MouseEvent) => {
    if (!editing()) return;
    e.preventDefault();
    canvas.menuAt(point(e));
  };
  const dropped = (e: DragEvent) => {
    e.preventDefault();
    if (store.draggingSymbol) {
      const spec = symbolById(store.draggingSymbol);
      const at = store.symbolAt;
      store.draggingSymbol = null;
      store.symbolAt = null;
      if (spec && at) void ops.create.symbol(spec, at);
      return;
    }
    store.dropClient = point(e);
    canvas.drop.drop();
  };
  const left = (e: DragEvent) => {
    if (e.relatedTarget instanceof Node && stage.contains(e.relatedTarget)) return;
    store.symbolAt = null;
    canvas.drop.leave();
  };
  stage.tabIndex = 0;
  const listeners: [EventTarget, string, EventListener, AddEventListenerOptions?][] = [
    [stage, 'pointerdown', down as EventListener],
    [stage, 'pointermove', move as EventListener],
    [stage, 'pointerup', up as EventListener],
    [stage, 'pointercancel', cancel as EventListener],
    [stage, 'lostpointercapture', () => canvas.pointer.cancel()],
    [stage, 'pointerleave', () => ((canvas.hovered = null), (store.pointerAt = null))],
    [stage, 'wheel', canvas.wheel.bind(canvas) as EventListener, { passive: false }],
    [stage, 'contextmenu', menu as EventListener],
    [stage, 'dblclick', double as EventListener],
    [stage, 'keydown', keydown as EventListener],
    [stage, 'keyup', keyup as EventListener],
    [stage, 'dragover', over as EventListener],
    [stage, 'drop', dropped as EventListener],
    [stage, 'dragleave', left as EventListener],
    [window, 'blur', () => ((view.spaceHeld = false), canvas.pointer.cancel())],
  ];
  for (const [on, type, listener, options] of listeners) on.addEventListener(type, listener, options);
  return () => {
    for (const [on, type, listener] of listeners) on.removeEventListener(type, listener);
  };
}
