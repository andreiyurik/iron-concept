import type { Box, Offset } from './geometry';

export interface SnapTarget {
  box: Box;
  label: string;
}

export interface Guide {
  axis: 'x' | 'y';
  at: number;
  from: number;
  to: number;
  label: string;
}

export interface Snapped extends Offset {
  guides: Guide[];
}

export interface SnapRules {
  targets: SnapTarget[];
  page: Box;
  grid: number | null;
  threshold: number;
}

type Axis = 'x' | 'y';

const NAMES: Record<Axis, [string, string, string]> = { x: ['left', 'centre', 'right'], y: ['top', 'middle', 'bottom'] };

function lines(box: Box, axis: Axis): [number, number, number] {
  const start = axis === 'x' ? box.x : box.y;
  const size = axis === 'x' ? box.width : box.height;
  return [start, start + size / 2, start + size];
}

function span(box: Box, axis: Axis): [number, number] {
  return axis === 'x' ? [box.y, box.y + box.height] : [box.x, box.x + box.width];
}

interface Candidate {
  at: number;
  box: Box | null;
  label: string;
  edge: string;
}

function candidates(rules: SnapRules, axis: Axis): Candidate[] {
  const page = lines(rules.page, axis).map((at, i) => ({ at, box: null, edge: NAMES[axis][i], label: `page ${NAMES[axis][i]}` }));
  const others = rules.targets.flatMap((t) => lines(t.box, axis).map((at, i) => ({ at, box: t.box, edge: NAMES[axis][i], label: `${NAMES[axis][i]} · ${t.label}` })));
  return [...others, ...page];
}

export function snapAxis(refs: number[], axis: Axis, rules: SnapRules, moving: Box): { by: number; guides: Guide[] } {
  let best: { by: number; distance: number } | null = null;
  const all = candidates(rules, axis);
  for (const ref of refs)
    for (const c of all) {
      const distance = Math.abs(c.at - ref);
      if (distance <= rules.threshold && (!best || distance < best.distance)) best = { by: c.at - ref, distance };
    }
  if (best) {
    const by = best.by;
    const snapped = refs.map((r) => r + by);
    const hit = all.filter((c) => snapped.some((r) => Math.abs(c.at - r) < 1e-6));
    const own = refs.length === 3 ? NAMES[axis] : null;
    const guides = hit.map((c) => {
      const [a, b] = span(moving, axis);
      const [ca, cb] = c.box ? span(c.box, axis) : span(rules.page, axis);
      const mine = own?.[snapped.findIndex((r) => Math.abs(c.at - r) < 1e-6)];
      return { axis, at: c.at, from: Math.min(a, ca), to: Math.max(b, cb), label: mine && mine !== c.edge ? `${mine} to ${c.label}` : c.label };
    });
    return { by, guides: dedupe(guides) };
  }
  if (rules.grid && rules.grid > 0) {
    const step = rules.grid;
    const nearest = refs.map((r) => Math.round(r / step) * step - r).sort((p, q) => Math.abs(p) - Math.abs(q))[0];
    if (nearest !== undefined && Math.abs(nearest) <= rules.threshold) return { by: nearest, guides: [] };
  }
  return { by: 0, guides: [] };
}

function dedupe(guides: Guide[]): Guide[] {
  const seen = new Map<number, Guide>();
  for (const g of guides) {
    const key = Math.round(g.at * 1000);
    const known = seen.get(key);
    if (!known) seen.set(key, g);
    else seen.set(key, { ...known, from: Math.min(known.from, g.from), to: Math.max(known.to, g.to) });
  }
  return [...seen.values()];
}

export function snapMove(box: Box, offset: Offset, rules: SnapRules, fixed: Axis | null = null): Snapped {
  const at = { ...box, x: box.x + offset.dx, y: box.y + offset.dy };
  const x = fixed === 'x' ? { by: 0, guides: [] } : snapAxis(lines(at, 'x'), 'x', rules, at);
  const y = fixed === 'y' ? { by: 0, guides: [] } : snapAxis(lines(at, 'y'), 'y', rules, at);
  const done = { ...at, x: at.x + x.by, y: at.y + y.by };
  const guides = [...x.guides, ...y.guides].map((g) => {
    const [a, b] = span(done, g.axis);
    return { ...g, from: Math.min(g.from, a), to: Math.max(g.to, b) };
  });
  return { dx: offset.dx + x.by, dy: offset.dy + y.by, guides };
}

export function snapEdge(value: number, axis: Axis, rules: SnapRules, moving: Box): { value: number; guides: Guide[] } {
  const { by, guides } = snapAxis([value], axis, rules, moving);
  return { value: value + by, guides };
}

export function thresholdFor(scale: number, pixels = 6): number {
  return pixels / Math.max(scale, 1e-6);
}
