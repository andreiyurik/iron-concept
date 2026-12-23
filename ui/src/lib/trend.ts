import type { Point, Quality } from './types';
import type { Width } from './history';

export type Columns = (number | null)[][];

export interface TrendRange {
  label: string;
  ms: number;
  width: Width;
  refreshMs: number;
}

export const RANGES: TrendRange[] = [
  { label: '10m', ms: 10 * 60_000, width: 'raw', refreshMs: 2_000 },
  { label: '1h', ms: 60 * 60_000, width: 'raw', refreshMs: 2_000 },
  { label: '8h', ms: 8 * 60 * 60_000, width: '1m', refreshMs: 15_000 },
  { label: '24h', ms: 24 * 60 * 60_000, width: '1m', refreshMs: 15_000 },
];

export const MAX_PENS = 6;

function held<T>(points: Point[], xs: number[], read: (point: Point) => T): (T | null)[] {
  let next = 0;
  let last: T | null = null;
  return xs.map((x) => {
    while (next < points.length && points[next].ts <= x) last = read(points[next++]);
    return last;
  });
}

export function align(pens: Point[][], from: number, to: number): Columns {
  const stamps = new Set<number>([from, to]);
  for (const points of pens) for (const p of points) if (p.ts > from && p.ts < to) stamps.add(p.ts);
  const xs = [...stamps].sort((a, b) => a - b);
  return [xs.map((x) => x / 1000), ...pens.map((points) => held(points, xs, (p) => p.value))];
}

export function qualitiesAt(pens: Point[][], seconds: (number | null)[]): (Quality | null)[][] {
  const xs = seconds.map((s) => Math.round((s ?? 0) * 1000));
  return pens.map((points) => held(points, xs, (p) => p.quality ?? null));
}
