import type { Point } from './types';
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

export function align(pens: Point[][], from: number, to: number): Columns {
  const stamps = new Set<number>([from, to]);
  for (const points of pens) for (const p of points) if (p.ts > from && p.ts < to) stamps.add(p.ts);
  const xs = [...stamps].sort((a, b) => a - b);
  const held = pens.map((points) => {
    let next = 0;
    let value: number | null = null;
    return xs.map((x) => {
      while (next < points.length && points[next].ts <= x) value = points[next++].value;
      return value;
    });
  });
  return [xs.map((x) => x / 1000), ...held];
}
