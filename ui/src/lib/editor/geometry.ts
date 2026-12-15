import type { Offset } from './model';

export interface Point {
  x: number;
  y: number;
}

export interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface Matrix {
  a: number;
  b: number;
  c: number;
  d: number;
  e: number;
  f: number;
}

export function through(m: Matrix, { x, y }: Point): Point {
  return { x: m.a * x + m.c * y + m.e, y: m.b * x + m.d * y + m.f };
}

export function boxThrough(m: Matrix, b: Box): Box {
  const corners = [
    { x: b.x, y: b.y },
    { x: b.x + b.width, y: b.y },
    { x: b.x, y: b.y + b.height },
    { x: b.x + b.width, y: b.y + b.height },
  ].map((p) => through(m, p));
  const xs = corners.map((p) => p.x);
  const ys = corners.map((p) => p.y);
  return { x: Math.min(...xs), y: Math.min(...ys), width: Math.max(...xs) - Math.min(...xs), height: Math.max(...ys) - Math.min(...ys) };
}

export function pixelBox(m: Matrix, box: Box, moved: Offset | null = null): Box {
  return boxThrough(m, { ...box, x: box.x + (moved?.dx ?? 0), y: box.y + (moved?.dy ?? 0) });
}

export function pick(path: number[] | null, selected: number[] | null): number[] | null {
  if (!path || path.length === 0) return null;
  if (selected && selected.length > 0 && selected.length <= path.length && selected.every((v, i) => path[i] === v)) return selected;
  return path.slice(0, 1);
}

export class Drag {
  moved = false;

  constructor(
    readonly path: number[],
    readonly pointer: number,
    private readonly start: Point,
    readonly base: Offset,
  ) {}

  offset(at: Point, lockAxis: boolean): Offset {
    let dx = Math.round(at.x - this.start.x);
    let dy = Math.round(at.y - this.start.y);
    if (lockAxis) {
      if (Math.abs(dx) > Math.abs(dy)) dy = 0;
      else dx = 0;
    }
    this.moved ||= dx !== 0 || dy !== 0;
    return { dx: this.base.dx + dx, dy: this.base.dy + dy };
  }
}

export class Rest {
  private timer: ReturnType<typeof setTimeout> | null = null;
  private current: string | null = null;

  constructor(
    private readonly delayMs: number,
    private readonly onrest: (key: string) => void,
  ) {}

  over(key: string | null): void {
    if (key === this.current) return;
    this.clear();
    this.current = key;
    if (key !== null) this.timer = setTimeout(() => this.onrest(key), this.delayMs);
  }

  clear(): void {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    this.current = null;
  }
}
