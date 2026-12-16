import { instanceIds, instantiate, transformFor, type SlotBinding } from '../symbols/instantiate';
import { SYMBOLS, type Slot, type SymbolSpec } from '../symbols/manifest';
import { flatten, type Edit, type Node } from './model';
import { reindented, sourceTree, type SourceElement } from './source';

const ROOT_ID = /^(.+)_(\d+)(?:-\d+)?$/;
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

export function recognise(node: Node, specs: readonly SymbolSpec[] = SYMBOLS): Instance | null {
  const id = node.attributes.id;
  const parsed = node.name === 'g' && id ? ROOT_ID.exec(id) : null;
  const spec = parsed ? specs.find((s) => stemOf(s) === parsed[1]) : undefined;
  if (!parsed || !spec) return null;
  const descendants = flatten(node).filter((n) => n !== node);
  const base = `${parsed[1]}_${parsed[2]}`;
  const slots = spec.slots.flatMap((slot) => stateOf(slot, descendants, base) ?? []);
  return { node, spec, id: id as string, base, slots };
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
