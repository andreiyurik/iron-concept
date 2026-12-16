import { boxThrough, IDENTITY, type Box, type Matrix, type Point } from './geometry';
import type { Node } from './model';
import { ownBox } from './resize';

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

function plain(m: DOMMatrix | SVGMatrix): Matrix {
  return { a: m.a, b: m.b, c: m.c, d: m.d, e: m.e, f: m.f };
}

export function toRootOf(root: SVGSVGElement | null, path: number[]): Matrix | null {
  if (!root) return null;
  if (path.length === 0) return IDENTITY;
  const drawn = rendered(root, path);
  const inverse = root.getScreenCTM()?.inverse();
  const own = drawn && typeof drawn.getScreenCTM === 'function' ? drawn.getScreenCTM() : null;
  return inverse && own ? plain(inverse.multiply(own)) : null;
}

export function boxOf(root: SVGSVGElement | null, node: Node): Box | null {
  const drawn = rendered(root, node.path);
  if (!root || !drawn || typeof drawn.getBBox !== 'function') return null;
  try {
    const m = toRootOf(root, node.path);
    if (!m) return null;
    const own = ownBox(node);
    const box = own ?? drawn.getBBox();
    if (own || box.width > 0 || box.height > 0) return boxThrough(m, box);
    const x = Number(node.attributes.x ?? 0);
    const y = Number(node.attributes.y ?? 0);
    return node.name === 'text' && Number.isFinite(x) && Number.isFinite(y) ? boxThrough(m, { x, y, width: 0, height: 0 }) : null;
  } catch {
    return null;
  }
}

export function hitAt(root: SVGSVGElement | null, client: Point, passes: (path: number[]) => boolean): number[] | null {
  if (!root) return null;
  for (const element of document.elementsFromPoint(client.x, client.y)) {
    if (element === root || !root.contains(element)) continue;
    const path = pathOf(root, element);
    if (path && !passes(path)) return path;
  }
  return null;
}

export class Touches {
  private readonly saved = new Map<Element, Map<string, string | null>>();

  set(element: Element | null, name: string, value: string | null): void {
    if (!element) return;
    const own = this.saved.get(element) ?? new Map<string, string | null>();
    if (!own.has(name)) own.set(name, element.getAttribute(name));
    this.saved.set(element, own);
    if (value === null) element.removeAttribute(name);
    else element.setAttribute(name, value);
  }

  restore(): void {
    for (const [element, names] of this.saved)
      for (const [name, value] of names) {
        if (value === null) element.removeAttribute(name);
        else element.setAttribute(name, value);
      }
    this.saved.clear();
  }

  forget(): void {
    this.saved.clear();
  }
}
