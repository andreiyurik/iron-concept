import { instanceIds, instantiate, transformFor, type SlotBinding } from '../symbols/instantiate';
import { SYMBOLS, type Slot, type SymbolSpec } from '../symbols/manifest';
import type { AttributeEdit, Edit, Node } from './model';
import { referencePattern } from './numbers';
import { nodesOf, reindented, sourceTree, type SourceElement } from './source';

export const COMMAND_VALUE = 'data-iron-command-value';

export interface SlotState {
  slot: Slot;
  nodes: Node[];
  present: boolean;
  bound: string | null;
}

export interface Instance {
  node: Node;
  spec: SymbolSpec;
  id: string;
  base: string;
  slots: SlotState[];
}

interface Variant {
  absent: ReadonlySet<string>;
  print: string;
}

export interface Shape {
  spec: SymbolSpec;
  kinds: ReadonlyMap<string, string>;
  variants: readonly Variant[];
}

export type Catalogue = readonly Shape[];

const GEOMETRY = ['d', 'cx', 'cy', 'r', 'rx', 'ry', 'x', 'y', 'width', 'height', 'points', 'x1', 'y1', 'x2', 'y2'];

export function descendantsOf(node: Node): Node[] {
  return node.children.flatMap((child) => [child, ...descendantsOf(child)]);
}

function printOf(nodes: readonly Node[]): string {
  return nodes
    .map((n) => `${n.name}|${GEOMETRY.map((name) => n.attributes[name] ?? '').join('|')}`)
    .sort()
    .join('\n');
}

function subtreeOf(node: Node): Node[] {
  return [node, ...descendantsOf(node)];
}

export function catalogueOf(entries: readonly { spec: SymbolSpec; source: string }[]): Catalogue {
  return entries.flatMap(({ spec, source }): Shape[] => {
    const root = nodesOf(source);
    if (!root) return [];
    const prefix = `${spec.id}-`;
    const below = descendantsOf(root);
    const kinds = new Map(below.flatMap((n) => (n.attributes.id?.startsWith(prefix) ? [[n.attributes.id.slice(prefix.length), n.name] as [string, string]] : [])));
    const optional = spec.slots.filter((slot) => slot.optional);
    const variants = Array.from({ length: 2 ** optional.length }, (_, mask): Variant => {
      const left = optional.filter((_slot, i) => (mask >> i) & 1);
      const absent = new Set(left.flatMap((slot) => slot.parts.map((p) => p.part)));
      const dropped = new Set(below.filter((n) => absent.has((n.attributes.id ?? '').slice(prefix.length)) && n.attributes.id?.startsWith(prefix)).flatMap(subtreeOf));
      return { absent, print: printOf(below.filter((n) => !dropped.has(n))) };
    });
    return [{ spec, kinds, variants }];
  });
}

export function stemOf(spec: SymbolSpec): string {
  return spec.id.replace(/-/g, '_');
}

export function freeInstanceId(spec: SymbolSpec, source: string, taken: ReadonlySet<string>): string {
  for (let n = 1; ; n++) {
    const candidate = `${stemOf(spec)}_${n}`;
    if (instanceIds(spec, source, candidate).every((id) => !taken.has(id))) return candidate;
  }
}

function partNode(descendants: Node[], base: string, part: string): Node | undefined {
  const wanted = new RegExp(`^${base.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}-${part}(?:-\\d+)?$`);
  return descendants.find((n) => wanted.test(n.attributes.id ?? ''));
}

function stateOf(slot: Slot, descendants: Node[], base: string): SlotState | null {
  const nodes = slot.parts.flatMap((p) => partNode(descendants, base, p.part) ?? []);
  if (nodes.length !== slot.parts.length && !(nodes.length === 0 && slot.optional)) return null;
  const reference = slot.kind === 'command' ? 'data-iron-command' : 'data-iron-tag';
  return { slot, nodes, present: nodes.length > 0, bound: nodes[0]?.attributes[reference] ?? null };
}

function baseOf(shape: Shape, descendants: Node[], print: string, id: string): string | null {
  for (const base of new Set([id, id.replace(/-\d+$/, '')])) {
    const fits = shape.variants.some(
      (variant) =>
        variant.print === print &&
        [...shape.kinds].every(([part, kind]) => variant.absent.has(part) || partNode(descendants, base, part)?.name === kind),
    );
    if (fits) return base;
  }
  return null;
}

export function recogniseIn(node: Node, catalogue: Catalogue): Instance | null {
  const id = node.attributes.id;
  if (node.name !== 'g' || !id) return null;
  const descendants = descendantsOf(node);
  const print = printOf(descendants);
  const found = catalogue.flatMap((shape) => {
    const base = baseOf(shape, descendants, print, id);
    return base === null ? [] : [{ shape, base }];
  });
  if (found.length !== 1) return null;
  const { shape, base } = found[0];
  const slots = shape.spec.slots.flatMap((slot) => stateOf(slot, descendants, base) ?? []);
  return { node, spec: shape.spec, id, base, slots };
}

export function renameEdits(inst: Instance, wanted: string): AttributeEdit[] {
  const prefix = `${inst.base}-`;
  const renames = new Map<string, string>([[inst.id, wanted]]);
  const nodes = subtreeOf(inst.node);
  for (const n of nodes) {
    const id = n.attributes.id;
    if (id?.startsWith(prefix)) renames.set(id, `${wanted}-${id.slice(prefix.length)}`);
  }
  return nodes.flatMap((n) =>
    Object.entries(n.attributes).flatMap(([attribute, value]): AttributeEdit[] => {
      const next =
        attribute === 'id'
          ? (renames.get(value) ?? value)
          : value.replace(referencePattern(attribute), (whole, lead: string, id: string) => (renames.has(id) ? `${lead}${renames.get(id)}` : whole));
      return next === value ? [] : [{ op: 'set', element: n.path, attribute, value: next }];
    }),
  );
}

export function renamedIds(inst: Instance, wanted: string): string[] {
  const prefix = `${inst.base}-`;
  return [wanted, ...descendantsOf(inst.node).flatMap((n) => (n.attributes.id?.startsWith(prefix) ? [`${wanted}-${n.attributes.id.slice(prefix.length)}`] : []))];
}

function elementById(text: string, element: SourceElement, id: string): SourceElement | null {
  const own = element.attributes.find((a) => a.name === 'id');
  if (own && text.slice(own.value.start, own.value.end) === id) return element;
  for (const child of element.children) {
    const found = elementById(text, child, id);
    if (found) return found;
  }
  return null;
}

function binding(slot: Slot, reference: string, value: string | null): SlotBinding {
  return slot.kind === 'command' ? { tag: reference, attributes: { [COMMAND_VALUE]: value ?? '' } } : { tag: reference };
}

function attributeEdits(state: SlotState, reference: string, value: string | null): Edit[] {
  const referenceAttribute = state.slot.kind === 'command' ? 'data-iron-command' : 'data-iron-tag';
  return state.slot.parts.flatMap((part, i): Edit[] => {
    const node = state.nodes[i];
    const element = node.attributes.id as string;
    const wanted: [string, string][] = [referenceAttribute, ...Object.keys(part.attributes)].map((name) => [
      name,
      name === referenceAttribute ? reference : name === COMMAND_VALUE ? (value ?? '') : part.attributes[name],
    ]);
    return wanted.filter(([name, v]) => node.attributes[name] !== v).map(([attribute, v]): Edit => ({ op: 'set', element, attribute, value: v }));
  });
}

function additionEdits(inst: Instance, state: SlotState, source: string, reference: string, value: string | null, inner: string): Edit[] {
  const made = instantiate(inst.spec, source, { id: inst.base, x: 0, y: 0, bind: { [state.slot.name]: binding(state.slot, reference, value) } }, new Set()).fragment;
  const tree = sourceTree(made);
  return state.slot.parts.flatMap((part, i): Edit[] => {
    const found = tree ? elementById(made, tree, `${inst.base}-${part.part}`) : null;
    if (!found) return [];
    return [{ op: 'add', parent: inst.node.path, index: inst.node.children.length + i, fragment: reindented(made, found, '', inner) }];
  });
}

export function slotEdits(inst: Instance, slotName: string, source: string, reference: string, value: string | null, inner: string): Edit[] {
  const state = inst.slots.find((s) => s.slot.name === slotName);
  if (!state) return [];
  return state.present ? attributeEdits(state, reference, value) : additionEdits(inst, state, source, reference, value, inner);
}

export function compatible(slot: Slot, tag: { type: string }): boolean {
  return slot.kind === 'bool' ? tag.type === 'bool' : slot.kind === 'numeric' ? tag.type !== 'bool' && tag.type !== 'string' : false;
}

const TRANSFORM = /^translate\((-?[\d.]+) (-?[\d.]+)\)(?: rotate\((90|180|270)\))?(?: scale\((-?[\d.]+)(?: (-?[\d.]+))?\))?$/;

export const SIZES = [50, 100, 200] as const;

export function percentOf(inst: Instance): number | null {
  const m = TRANSFORM.exec(inst.node.attributes.transform ?? '');
  if (!m) return null;
  const sx = Number(m[4] ?? 1);
  const sy = Number(m[5] ?? m[4] ?? 1);
  return sx === sy ? Math.round(sx * 100) : null;
}

export function resizedTransform(inst: Instance, percent: number): string | null {
  const m = TRANSFORM.exec(inst.node.attributes.transform ?? '');
  if (!m) return null;
  const { spec } = inst;
  const turn = Number(m[3] ?? 0) as 0 | 90 | 180 | 270;
  const sx = Number(m[4] ?? 1);
  const sy = Number(m[5] ?? m[4] ?? 1);
  const sideways = turn === 90 || turn === 270;
  const width = sideways ? sy * spec.size.height : sx * spec.size.width;
  const height = sideways ? sx * spec.size.width : sy * spec.size.height;
  const offset: Record<number, [number, number]> = { 0: [0, 0], 90: [width, 0], 180: [width, height], 270: [0, height] };
  const x = Number(m[1]) - offset[turn][0];
  const y = Number(m[2]) - offset[turn][1];
  const factor = percent / 100;
  return transformFor(spec, {
    x,
    y,
    rotate: turn,
    width: (sideways ? spec.size.height : spec.size.width) * factor,
    height: (sideways ? spec.size.width : spec.size.height) * factor,
  });
}
