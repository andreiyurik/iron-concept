export interface Point {
  x: number;
  y: number;
}

export interface Offset {
  dx: number;
  dy: number;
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

export const IDENTITY: Matrix = { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 };

const EPSILON = 1e-9;

export function through(m: Matrix, { x, y }: Point): Point {
  return { x: m.a * x + m.c * y + m.e, y: m.b * x + m.d * y + m.f };
}

export function multiply(m: Matrix, n: Matrix): Matrix {
  return {
    a: m.a * n.a + m.c * n.b,
    b: m.b * n.a + m.d * n.b,
    c: m.a * n.c + m.c * n.d,
    d: m.b * n.c + m.d * n.d,
    e: m.a * n.e + m.c * n.f + m.e,
    f: m.b * n.e + m.d * n.f + m.f,
  };
}

export function invert(m: Matrix): Matrix | null {
  const det = m.a * m.d - m.b * m.c;
  if (Math.abs(det) < EPSILON) return null;
  return {
    a: m.d / det,
    b: -m.b / det,
    c: -m.c / det,
    d: m.a / det,
    e: (m.c * m.f - m.d * m.e) / det,
    f: (m.b * m.e - m.a * m.f) / det,
  };
}

export function deltaInto(toLocal: Matrix, { dx, dy }: Offset): Offset {
  return { dx: toLocal.a * dx + toLocal.c * dy, dy: toLocal.b * dx + toLocal.d * dy };
}

export function axisAligned(m: Matrix): boolean {
  return Math.abs(m.b) < EPSILON && Math.abs(m.c) < EPSILON && m.a > 0 && m.d > 0;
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

export function moved(box: Box, offset: Offset | null): Box {
  return offset ? { ...box, x: box.x + offset.dx, y: box.y + offset.dy } : box;
}

export function pixelBox(m: Matrix, box: Box, offset: Offset | null = null): Box {
  const b = boxThrough(m, moved(box, offset));
  const x = Math.round(b.x);
  const y = Math.round(b.y);
  return { x, y, width: Math.round(b.x + b.width) - x, height: Math.round(b.y + b.height) - y };
}

export function union(boxes: Box[]): Box | null {
  if (boxes.length === 0) return null;
  const x = Math.min(...boxes.map((b) => b.x));
  const y = Math.min(...boxes.map((b) => b.y));
  const right = Math.max(...boxes.map((b) => b.x + b.width));
  const bottom = Math.max(...boxes.map((b) => b.y + b.height));
  return { x, y, width: right - x, height: bottom - y };
}

export function normalized(a: Point, b: Point): Box {
  return { x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), width: Math.abs(a.x - b.x), height: Math.abs(a.y - b.y) };
}

export function intersects(a: Box, b: Box): boolean {
  const e = 1e-6;
  return a.x <= b.x + b.width + e && b.x <= a.x + a.width + e && a.y <= b.y + b.height + e && b.y <= a.y + a.height + e;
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
