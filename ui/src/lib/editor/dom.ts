import { boxThrough, type Box } from './geometry';

export function rendered(root: SVGSVGElement | null, path: number[]): SVGGraphicsElement | null {
  let at: Element | null = root;
  for (const i of path) at = at?.children[i] ?? null;
  return at as SVGGraphicsElement | null;
}

export function pathOf(root: SVGSVGElement | null, target: EventTarget | null): number[] | null {
  if (!root || !(target instanceof Element) || target === root || !root.contains(target)) return null;
  const path: number[] = [];
  for (let at: Element = target; at !== root; at = at.parentElement as Element) path.unshift([...(at.parentElement?.children ?? [])].indexOf(at));
  return path;
}

export function boxOf(root: SVGSVGElement | null, path: number[]): Box | null {
  const drawn = rendered(root, path);
  if (!root || !drawn || typeof drawn.getBBox !== 'function') return null;
  try {
    const toRoot = root.getScreenCTM()?.inverse().multiply(drawn.getScreenCTM() ?? new DOMMatrix());
    return toRoot ? boxThrough(toRoot, drawn.getBBox()) : null;
  } catch {
    return null;
  }
}
