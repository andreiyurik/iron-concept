import { normalized, union, type Box, type Point } from './geometry';
import type { Handle } from './resize';
import { marqueeHits, oneLevelIn, pickAt, toggled } from './selection';
import { snapEdge, snapMove, type Guide, type SnapRules } from './snap';

export interface Press {
  pointerId: number;
  client: Point;
  button: number;
  shift: boolean;
  free: boolean;
  alt: boolean;
  touch: boolean;
}

export type Grip = { kind: 'box'; handle: Handle } | { kind: 'end'; end: 1 | 2 };

export interface PointerHost {
  readonly editable: boolean;
  readonly selection: number[][];
  readonly spaceHeld: boolean;
  toPage(client: Point): Point;
  hitAt(client: Point): number[] | null;
  boxOf(path: number[]): Box | undefined;
  sourceOf(path: number[]): Box | null;
  candidates(): number[][];
  movingPaths(): number[][];
  canMove(paths: number[][]): boolean;
  rules(excluding: number[][]): SnapRules;
  select(paths: number[][]): void;
  drag(paths: number[][], dx: number, dy: number): void;
  commitMove(): void;
  resizeStart(grip: Grip): Box | null;
  resizeTo(grip: Grip, box: Box | null, point: Point, proportional: boolean, fromCentre: boolean): void;
  resizeEnd(commit: boolean): void;
  show(state: { marquee?: Box | null; guides?: Guide[]; draft?: Draft | null }): void;
  readonly drawing: boolean;
  drawn(from: Point, to: Point, dragged: boolean): void;
  panBy(dx: number, dy: number): void;
  menuAt(client: Point): void;
  precision(): number;
}

type Gesture =
  | { kind: 'move'; id: number; start: Point; paths: number[][]; box: Box | null; moved: boolean; hit: number[] | null; picked: number[]; wasSelected: boolean; rules: SnapRules }
  | { kind: 'resize'; id: number; grip: Grip; from: Box | null; rules: SnapRules }
  | { kind: 'marquee'; id: number; start: Point; prior: number[][] }
  | { kind: 'pan'; id: number; last: Point }
  | { kind: 'draw'; id: number; start: Point; end: Point; dragged: boolean };

export interface Draft {
  from: Point;
  to: Point;
  box: Box;
}

function snapTo(at: Point, step: number | null): Point {
  return step ? { x: Math.round(at.x / step) * step, y: Math.round(at.y / step) * step } : { x: Math.round(at.x), y: Math.round(at.y) };
}

export const DRAG_SLOP_PX = 3;
export const LONG_PRESS_MS = 500;
const LONG_PRESS_SLOP_PX = 8;

export class PagePointer {
  private gesture: Gesture | null = null;
  private downAt: Point | null = null;
  private longPress: ReturnType<typeof setTimeout> | null = null;

  constructor(private readonly host: PointerHost) {}

  get active(): boolean {
    return this.gesture !== null;
  }

  get kind(): Gesture['kind'] | null {
    return this.gesture?.kind ?? null;
  }

  down(press: Press, grip: Grip | null = null): boolean {
    if (this.gesture) {
      this.cancel();
      return false;
    }
    this.downAt = press.client;
    const h = this.host;
    if (press.button === 1 || (press.button === 0 && h.spaceHeld)) return this.begin({ kind: 'pan', id: press.pointerId, last: press.client });
    if (press.button !== 0 || !h.editable) return false;
    const start = h.toPage(press.client);
    if (h.drawing) {
      const from = snapTo(start, h.rules([]).grid);
      return this.begin({ kind: 'draw', id: press.pointerId, start: from, end: from, dragged: false });
    }
    if (press.touch) this.longPress = setTimeout(() => this.long(press.client), LONG_PRESS_MS);
    if (grip) {
      const from = h.resizeStart(grip);
      return this.begin({ kind: 'resize', id: press.pointerId, grip, from, rules: h.rules(h.selection) });
    }
    const hit = h.hitAt(press.client);
    const picked = pickAt(hit, h.selection);
    if (!picked) {
      const additive = press.shift || press.free;
      if (!additive) h.select([]);
      return this.begin({ kind: 'marquee', id: press.pointerId, start, prior: additive ? h.selection : [] });
    }
    if (press.shift || press.free) {
      h.select(toggled(h.selection, picked));
      return false;
    }
    const wasSelected = h.selection.some((s) => s.length === picked.length && s.every((v, i) => picked[i] === v));
    if (!wasSelected) h.select([picked]);
    const paths = h.movingPaths();
    const sources = paths.map((p) => h.sourceOf(p));
    const box = sources.every((b): b is Box => b !== null) ? union(sources) : null;
    if (!h.canMove(paths)) return false;
    return this.begin({ kind: 'move', id: press.pointerId, start, paths, box, moved: false, hit, picked, wasSelected, rules: h.rules(paths) });
  }

  private begin(gesture: Gesture): boolean {
    this.gesture = gesture;
    return true;
  }

  private long(client: Point): void {
    this.longPress = null;
    this.cancel();
    this.host.menuAt(client);
  }

  private clearLong(client?: Point): void {
    if (!this.longPress) return;
    if (client && this.downAt && Math.hypot(client.x - this.downAt.x, client.y - this.downAt.y) < LONG_PRESS_SLOP_PX) return;
    clearTimeout(this.longPress);
    this.longPress = null;
  }

  move(pointerId: number, client: Point, shift: boolean, free: boolean, alt: boolean): void {
    const g = this.gesture;
    this.clearLong(client);
    if (!g || g.id !== pointerId) return;
    const h = this.host;
    if (g.kind === 'pan') {
      h.panBy(client.x - g.last.x, client.y - g.last.y);
      g.last = client;
      return;
    }
    const at = h.toPage(client);
    if (g.kind === 'draw') {
      if (this.downAt && Math.hypot(client.x - this.downAt.x, client.y - this.downAt.y) >= DRAG_SLOP_PX) g.dragged = true;
      g.end = free ? { x: Math.round(at.x), y: Math.round(at.y) } : snapTo(at, h.rules([]).grid);
      h.show({ draft: { from: g.start, to: g.end, box: normalized(g.start, g.end) } });
      return;
    }
    if (g.kind === 'marquee') {
      const area = normalized(g.start, at);
      const hits = marqueeHits(h.candidates(), (p) => h.boxOf(p), area);
      h.select([...g.prior, ...hits.filter((p) => !g.prior.some((q) => q.join('/') === p.join('/')))]);
      h.show({ marquee: area });
      return;
    }
    if (g.kind === 'resize') {
      const k = h.precision();
      const snapped = free ? { point: { x: Math.round(at.x * k) / k, y: Math.round(at.y * k) / k }, guides: [] } : this.snapPoint(at, g);
      h.resizeTo(g.grip, g.from, snapped.point, shift, alt);
      h.show({ guides: snapped.guides });
      return;
    }
    if (!g.moved && this.downAt && Math.hypot(client.x - this.downAt.x, client.y - this.downAt.y) < DRAG_SLOP_PX) return;
    g.moved = true;
    const k = h.precision();
    let dx = Math.round((at.x - g.start.x) * k) / k;
    let dy = Math.round((at.y - g.start.y) * k) / k;
    const fixed = shift ? (Math.abs(dx) > Math.abs(dy) ? 'y' : 'x') : null;
    if (fixed === 'y') dy = 0;
    if (fixed === 'x') dx = 0;
    const snapped = free || !g.box ? { dx, dy, guides: [] } : snapMove(g.box, { dx, dy }, g.rules, fixed);
    h.drag(g.paths, Math.round(snapped.dx * k) / k, Math.round(snapped.dy * k) / k);
    h.show({ guides: snapped.guides });
  }

  private snapPoint(at: Point, g: Extract<Gesture, { kind: 'resize' }>): { point: Point; guides: Guide[] } {
    const box = g.from ?? { x: at.x, y: at.y, width: 0, height: 0 };
    const x = snapEdge(at.x, 'x', g.rules, box);
    const y = snapEdge(at.y, 'y', g.rules, box);
    const k = this.host.precision();
    return { point: { x: Math.round(x.value * k) / k, y: Math.round(y.value * k) / k }, guides: [...x.guides, ...y.guides] };
  }

  up(pointerId: number): void {
    const g = this.gesture;
    this.clearLong();
    if (!g || g.id !== pointerId) return;
    this.gesture = null;
    this.host.show({ marquee: null, guides: [], draft: null });
    if (g.kind === 'draw') this.host.drawn(g.start, g.end, g.dragged);
    if (g.kind === 'resize') this.host.resizeEnd(true);
    if (g.kind !== 'move') return;
    if (g.moved) this.host.commitMove();
    else if (g.wasSelected) {
      const deeper = oneLevelIn(g.hit, g.picked);
      if (deeper) this.host.select([deeper]);
    }
  }

  cancel(): boolean {
    const g = this.gesture;
    this.clearLong();
    if (!g) return false;
    this.gesture = null;
    this.host.show({ marquee: null, guides: [], draft: null });
    if (g.kind === 'move') this.host.drag(g.paths, 0, 0);
    if (g.kind === 'resize') this.host.resizeEnd(false);
    if (g.kind === 'marquee') this.host.select(g.prior);
    return true;
  }
}
