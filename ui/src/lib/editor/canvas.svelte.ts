import { rowText } from './describe';
import { boxOf, hitAt, rendered, toRootOf, Touches } from './dom';
import type { Box, Point } from './geometry';
import { TagDrop } from './gestures';
import { drawn, findById, flatten, key, movable, nodeAt, type AttributeChange, type AttributeEdit, type Node } from './model';
import type { Operations } from './operations.svelte';
import { PagePointer, type Draft, type Grip, type PointerHost } from './pointer';
import { pickAt, within } from './selection';
import { thresholdFor, type Guide, type SnapRules } from './snap';
import type { EditorStore } from './store.svelte';
import type { ViewState } from './view.svelte';
import type { View } from './zoom';

export const HIDDEN_CLASS = 'iron-editor-hidden';

interface Pinch {
  from: View;
  distance: number;
  centre: Point;
}

export class Canvas implements PointerHost {
  root = $state.raw<SVGSVGElement | null>(null);
  boxes = $state.raw(new Map<string, Box>());
  hovered = $state.raw<number[] | null>(null);
  marquee = $state.raw<Box | null>(null);
  guides = $state.raw<Guide[]>([]);
  draft = $state.raw<Draft | null>(null);
  editingText = $state.raw<number[] | null>(null);
  renders = $state(0);
  stage: HTMLElement | null = null;
  readonly pointer: PagePointer;
  readonly drop: TagDrop;
  private readonly touches = new Touches();
  private readonly fingers = new Map<number, Point>();
  private pinching: Pinch | null = null;

  constructor(
    readonly store: EditorStore,
    readonly ops: Operations,
    readonly view: ViewState,
    private readonly menu: (client: Point) => void,
  ) {
    this.pointer = new PagePointer(this);
    this.drop = new TagDrop({
      get editable() {
        return store.editable;
      },
      get dragging() {
        return store.dragging;
      },
      set dragging(tag) {
        store.dragging = tag;
      },
      get draggingCommand() {
        return store.draggingCommand;
      },
      set draggingCommand(command) {
        store.draggingCommand = command;
      },
      get dropTarget() {
        return store.dropTarget;
      },
      set dropTarget(path) {
        store.dropTarget = path;
      },
      get dropAt() {
        return store.dropAt;
      },
      set dropAt(at) {
        store.dropAt = at;
      },
      select: (path) => store.select(path),
      check: (path, tag) => store.check(path, tag),
      bind: (path, tag) => ops.slots.dropTag(path, tag),
      bindCommand: (path, command) => void ops.bindings.bindCommandAt(path, command),
      createAt: (at, tag, command) => void ops.dropped(at, tag, command),
    });
    store.measures = { box: (p) => this.boxes.get(key(p)), toRoot: (p) => toRootOf(this.root, p), page: () => view.page };
  }

  get editable(): boolean {
    return this.store.editable;
  }

  get selection(): number[][] {
    return this.store.selection;
  }

  get spaceHeld(): boolean {
    return this.view.spaceHeld;
  }

  get nodes(): Node[] {
    return this.store.root ? flatten(this.store.root).filter((n) => n.path.length > 0) : [];
  }

  stagePoint(client: Point): Point {
    const r = this.stage?.getBoundingClientRect();
    return r ? { x: client.x - r.left, y: client.y - r.top } : client;
  }

  toPage(client: Point): Point {
    return this.view.toPage(this.stagePoint(client));
  }

  hitAt(client: Point): number[] | null {
    return hitAt(this.root, client, (p) => this.store.isLocked(p) || this.store.isHidden(p));
  }

  pickAt(client: Point): number[] | null {
    return pickAt(this.hitAt(client), this.store.selection);
  }

  boxOf(path: number[]): Box | undefined {
    return this.boxes.get(key(path));
  }

  sourceOf(path: number[]): Box | null {
    return this.store.sourceBox(path);
  }

  candidates(): number[][] {
    return (this.store.root?.children ?? []).filter((c) => drawn(c) && !this.store.isLocked(c.path) && !this.store.isHidden(c.path)).map((c) => c.path);
  }

  movingPaths(): number[][] {
    return this.store.moving();
  }

  canMove(paths: number[][]): boolean {
    const root = this.store.root;
    return !!root && paths.length > 0 && paths.every((p) => {
      const node = nodeAt(root, p);
      return node !== undefined && movable(node);
    });
  }

  rules(excluding: number[][]): SnapRules {
    const related = (p: number[]) => excluding.some((e) => within(e, p) || within(p, e));
    const targets = this.nodes.flatMap((n) => {
      const box = this.store.sourceBox(n.path);
      return box && !related(n.path) && !this.store.isHidden(n.path) ? [{ box, label: rowText(n).primary || n.name }] : [];
    });
    return { targets, page: this.view.page, grid: this.view.snapStep, threshold: thresholdFor(this.view.scale) };
  }

  select(paths: number[][]): void {
    this.store.selectMany(paths);
  }

  private draggedFrom: string | null | undefined = undefined;

  drag(paths: number[][], dx: number, dy: number): void {
    if (this.draggedFrom === undefined) this.draggedFrom = this.store.hash;
    if (dx === 0 && dy === 0) this.draggedFrom = undefined;
    this.store.drag(paths, dx, dy);
  }

  commitMove(): void {
    const from = this.draggedFrom ?? null;
    this.draggedFrom = undefined;
    void this.store.commitDrag(from);
  }

  resizeStart(): Box | null {
    return this.ops.resizeStart();
  }

  resizeTo(grip: Grip, from: Box | null, point: Point, proportional: boolean, fromCentre: boolean): void {
    this.ops.resizeTo(grip, from, point, proportional, fromCentre);
  }

  resizeEnd(commit: boolean): void {
    this.ops.resizeEnd(commit);
  }

  get drawing(): boolean {
    return this.view.tool !== null;
  }

  drawn(from: Point, to: Point, dragged: boolean): void {
    const tool = this.view.tool;
    this.view.tool = null;
    if (tool) void this.ops.create.shape(tool, { from, to, dragged });
  }

  show(state: { marquee?: Box | null; guides?: Guide[]; draft?: Draft | null }): void {
    if (state.marquee !== undefined) this.marquee = state.marquee;
    if (state.draft !== undefined) this.draft = state.draft;
    if (state.guides !== undefined && (state.guides.length > 0 || this.guides.length > 0)) this.guides = state.guides;
  }

  panBy(dx: number, dy: number): void {
    this.view.pan(dx, dy);
  }

  editTextAt(client: Point): boolean {
    const hit = this.hitAt(client);
    const node = hit && this.store.root ? nodeAt(this.store.root, hit) : undefined;
    if (!hit || !node || (node.name !== 'text' && node.name !== 'tspan') || node.children.length > 0 || !this.store.editable) return false;
    this.store.select(hit);
    this.editingText = hit;
    return true;
  }

  menuAt(client: Point): void {
    const picked = this.pickAt(client);
    if (!picked) this.store.deselect();
    else if (!this.store.isSelected(picked)) this.store.select(picked);
    this.store.pointerAt = this.toPage(client);
    this.menu(client);
  }

  precision(): number {
    return this.view.scale >= 4 ? 10 : 1;
  }

  measure(only: Node[] = this.nodes): void {
    const all = only === this.nodes || only.length === this.nodes.length;
    const next = new Map(all ? [] : this.boxes);
    for (const node of only) {
      const box = boxOf(this.root, node);
      if (box) next.set(key(node.path), box);
      else next.delete(key(node.path));
    }
    this.boxes = next;
  }

  rendered(svg: SVGSVGElement): void {
    this.renders++;
    this.touches.forget();
    this.root = svg;
    this.applyHidden();
    this.measure();
  }

  applyHidden(): void {
    for (const node of this.nodes) rendered(this.root, node.path)?.classList.toggle(HIDDEN_CLASS, this.store.hidden.has(key(node.path)));
  }

  private pathOfAddress(address: AttributeEdit['element']): number[] | null {
    const root = this.store.root;
    if (!root) return null;
    return typeof address === 'string' ? (findById(root, address)?.path ?? null) : address;
  }

  preview(): void {
    this.touches.restore();
    const moved = this.store.offset;
    for (const path of moved?.paths ?? []) {
      const element = rendered(this.root, path);
      const own = element?.getAttribute('transform');
      const { dx, dy } = this.store.inParent(path, moved as { dx: number; dy: number });
      this.touches.set(element, 'transform', `translate(${dx} ${dy})${own ? ` ${own}` : ''}`);
    }
    for (const edit of this.ops.preview?.edits ?? []) {
      const path = this.pathOfAddress(edit.element);
      const node = path && this.store.root ? nodeAt(this.store.root, path) : undefined;
      if (!path || !node || node.attributes['data-iron-fill'] !== undefined) continue;
      this.touches.set(rendered(this.root, path), edit.attribute, edit.op === 'set' ? edit.value : null);
    }
  }

  patch(changes: AttributeChange[]): void {
    this.touches.restore();
    for (const { path, attribute, value } of changes) {
      const element = rendered(this.root, path);
      if (value === null) element?.removeAttribute(attribute);
      else element?.setAttribute(attribute, value);
    }
    const touched = (path: number[]) => changes.some((c) => within(c.path, path) || within(path, c.path));
    this.measure(this.nodes.filter((n) => touched(n.path)));
    this.preview();
  }

  wheel(e: WheelEvent): void {
    e.preventDefault();
    const scale = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? 400 : 1;
    if (e.ctrlKey || e.metaKey) this.view.wheel(e.deltaY * scale, this.stagePoint({ x: e.clientX, y: e.clientY }));
    else if (e.shiftKey && e.deltaX === 0) this.view.pan(-e.deltaY * scale, 0);
    else this.view.pan(-e.deltaX * scale, -e.deltaY * scale);
  }

  finger(e: PointerEvent, phase: 'down' | 'move' | 'up'): boolean {
    if (e.pointerType !== 'touch') return false;
    if (phase === 'up') {
      this.fingers.delete(e.pointerId);
      if (this.fingers.size < 2) this.pinching = null;
      return false;
    }
    this.fingers.set(e.pointerId, this.stagePoint({ x: e.clientX, y: e.clientY }));
    const [a, b] = [...this.fingers.values()];
    if (this.fingers.size !== 2 || !a || !b) return this.pinching !== null;
    const centre = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
    const distance = Math.max(1, Math.hypot(a.x - b.x, a.y - b.y));
    if (phase === 'down' || !this.pinching) {
      this.pointer.cancel();
      this.pinching = { from: this.view.current, distance, centre };
      return true;
    }
    this.view.pinch(this.pinching.from, distance / this.pinching.distance, this.pinching.centre, centre);
    return true;
  }

  cursor(): string {
    const kind = this.pointer.kind;
    if (kind === 'pan') return 'grabbing';
    if (this.view.spaceHeld) return 'grab';
    if (kind === 'move') return 'move';
    if (kind === 'marquee' || kind === 'draw' || (this.view.tool && this.store.editable)) return 'crosshair';
    const hovered = this.hovered;
    if (!hovered || this.store.mode !== 'edit') return 'default';
    if (!this.store.editable) return 'not-allowed';
    return this.store.isSelected(hovered) && this.canMove(this.store.moving()) ? 'move' : 'default';
  }
}
