import { number } from './numbers';

export interface PathShape {
  points: [number, number][];
  curved: boolean;
}

const TOKEN = /([MmLlHhVvZzCcSsQqTtAa])|([-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?)/g;
const ARGS: Record<string, number> = { m: 2, l: 2, h: 1, v: 1, z: 0, c: 6, s: 4, q: 4, t: 2, a: 7 };

export function readPath(d: string): PathShape | null {
  const tokens = [...d.matchAll(TOKEN)].map((m) => m[0]);
  const points: [number, number][] = [];
  let curved = false;
  let x = 0;
  let y = 0;
  let start: [number, number] = [0, 0];
  let command = '';
  let i = 0;
  while (i < tokens.length) {
    if (/[A-Za-z]/.test(tokens[i])) command = tokens[i++];
    const lower = command.toLowerCase();
    const count = ARGS[lower];
    if (count === undefined) return null;
    if (count === 0) {
      [x, y] = start;
      points.push([x, y]);
      if (i < tokens.length && !/[A-Za-z]/.test(tokens[i])) return null;
      continue;
    }
    const args = tokens.slice(i, i + count).map(Number);
    if (args.length < count || args.some((n) => !Number.isFinite(n))) return null;
    i += count;
    const relative = command !== command.toUpperCase();
    if (lower === 'h') x = relative ? x + args[0] : args[0];
    else if (lower === 'v') y = relative ? y + args[0] : args[0];
    else {
      const [ex, ey] = args.slice(-2);
      x = relative ? x + ex : ex;
      y = relative ? y + ey : ey;
    }
    if (!['m', 'l', 'h', 'v'].includes(lower)) curved = true;
    if (lower === 'm') {
      start = [x, y];
      command = relative ? 'l' : 'L';
    }
    points.push([x, y]);
  }
  return points.length > 0 ? { points, curved } : null;
}

export function describePath(d: string | undefined): string {
  const shape = d ? readPath(d) : null;
  if (!shape) return d ? 'path' : 'no d';
  const xs = shape.points.map((p) => p[0]);
  const ys = shape.points.map((p) => p[1]);
  const width = Math.max(...xs) - Math.min(...xs);
  const height = Math.max(...ys) - Math.min(...ys);
  if (!shape.curved && shape.points.length === 2) {
    const [[x1, y1], [x2, y2]] = shape.points;
    if (y1 === y2) return `line x ${number(x1)} → ${number(x2)}`;
    if (x1 === x2) return `line y ${number(y1)} → ${number(y2)}`;
  }
  const kind = shape.curved ? 'curve' : `${shape.points.length - 1} segments`;
  return `${kind} · ${number(width)} × ${number(height)}`;
}
