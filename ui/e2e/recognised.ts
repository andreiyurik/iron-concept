import { catalogueOf, recogniseIn, type Instance } from '../src/lib/editor/instances';
import type { Node } from '../src/lib/editor/model';
import { nodesOf } from '../src/lib/editor/source';
import { instantiate } from '../src/lib/symbols/instantiate';
import { SYMBOLS, type SymbolSpec } from '../src/lib/symbols/manifest';
import { sourceOf } from './symbols';

export const CATALOGUE = catalogueOf(SYMBOLS.map((spec) => ({ spec, source: sourceOf(spec) })));

export function recognise(node: Node): Instance | null {
  return recogniseIn(node, CATALOGUE);
}

export function placedNode(spec: SymbolSpec, id: string, bound = true): Node {
  const bind = bound
    ? Object.fromEntries(spec.slots.map((slot) => [slot.name, slot.kind === 'command' ? { tag: 'a.b', attributes: { 'data-iron-command-value': 'true' } } : { tag: 'a.b' }]))
    : {};
  const fragment = instantiate(spec, sourceOf(spec), { id, x: 10, y: 20, bind }, new Set()).fragment;
  const node = nodesOf(fragment);
  if (!node) throw new Error(`${spec.id} did not parse`);
  return node;
}

export function withAttribute(node: Node, path: number[], attribute: string, value: string): Node {
  if (path.length === 0) return { ...node, attributes: { ...node.attributes, [attribute]: value } };
  const [head, ...rest] = path;
  return { ...node, children: node.children.map((child, i) => (i === head ? withAttribute(child, rest, attribute, value) : child)) };
}
