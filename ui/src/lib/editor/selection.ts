import { intersects, type Box } from './geometry';

export function within(ancestor: number[], path: number[]): boolean {
  return ancestor.length <= path.length && ancestor.every((v, i) => path[i] === v);
}

export function compare(a: number[], b: number[]): number {
  for (let i = 0; i < Math.min(a.length, b.length); i++) if (a[i] !== b[i]) return a[i] - b[i];
  return a.length - b.length;
}

export function samePath(a: number[], b: number[]): boolean {
  return a.length === b.length && within(a, b);
}

export function topmost(paths: number[][]): number[][] {
  const sorted = [...paths].sort(compare);
  return sorted.filter((p, i) => p.length > 0 && !sorted.some((q, j) => j !== i && q.length < p.length && within(q, p)) && sorted.findIndex((q) => samePath(q, p)) === i);
}

export function pickAt(hit: number[] | null, selection: number[][]): number[] | null {
  if (!hit || hit.length === 0) return null;
  const held = selection.filter((s) => s.length > 0 && within(s, hit)).sort((a, b) => b.length - a.length)[0];
  if (held) return held;
  const scopes = selection.map((s) => s.slice(0, -1)).filter((scope) => scope.length > 0 && scope.length < hit.length && within(scope, hit));
  const scope = scopes.sort((a, b) => b.length - a.length)[0];
  return hit.slice(0, (scope?.length ?? 0) + 1);
}

export function oneLevelIn(hit: number[] | null, picked: number[]): number[] | null {
  return hit && hit.length > picked.length && within(picked, hit) ? hit.slice(0, picked.length + 1) : null;
}

export function toggled(selection: number[][], path: number[]): number[][] {
  return selection.some((s) => samePath(s, path)) ? selection.filter((s) => !samePath(s, path)) : [...selection, path];
}

export function unlocked(selection: number[][], locked: (path: number[]) => boolean): { paths: number[][]; skipped: number } {
  const all = topmost(selection);
  const paths = all.filter((p) => !locked(p));
  return { paths, skipped: all.length - paths.length };
}

export function lockedNotice(skipped: number, left: number, name = ''): string {
  const which = name ? ` (${name} is locked)` : '';
  if (left === 0) return `${skipped === 1 ? 'The selection holds' : `All ${skipped} selected elements hold`} a locked element${which}: unlock it in the tree (L) to change ${skipped === 1 ? 'it' : 'them'}.`;
  return `${skipped} element${skipped === 1 ? ' was' : 's were'} left out for a lock${which}; the rest ${left === 1 ? 'was' : 'were'} changed.`;
}

export function marqueeHits(candidates: number[][], boxOf: (path: number[]) => Box | undefined, area: Box): number[][] {
  return candidates.filter((path) => {
    const box = boxOf(path);
    return box !== undefined && intersects(box, area);
  });
}
