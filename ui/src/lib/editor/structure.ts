import type { Offset } from './geometry';
import { bindings, drawn, moveEdits, nodeAt, UNDRAWN, type AttributeEdit, type Edit, type Node } from './model';
import { compare, samePath, topmost, within } from './selection';
import { idsOf, indentOf, indentUnit, newline, reindented, sourceAt, sourceTree, uniqueIds, withIds, type SourceElement } from './source';

export interface Doc {
  root: Node;
  text: string;
  source: SourceElement;
}

export interface Plan {
  label: string;
  edits: Edit[];
  undo: Edit[];
  select: number[][];
}

export type Planned = Plan | { refused: string };

export type Order = 'forward' | 'backward' | 'front' | 'back';

export interface Pasted {
  fragment: string;
  node: Node;
  offset: Offset;
}

export function docOf(root: Node, text: string): Doc | null {
  const source = sourceTree(text);
  return source ? { root, text, source } : null;
}

function element(doc: Doc, path: number[]): SourceElement {
  const found = sourceAt(doc.source, path);
  if (!found) throw new Error(`no element at /${path.join('/')}`);
  return found;
}

function own(doc: Doc, path: number[]): string {
  const e = element(doc, path);
  return doc.text.slice(e.span.start, e.span.end);
}

function count(n: number, word: string): string {
  return `${n} ${word}${n === 1 ? '' : 's'}`;
}

export function afterRemove(path: number[], removed: number[]): number[] | null {
  if (within(removed, path)) return null;
  const d = removed.length - 1;
  if (path.length > d && within(removed.slice(0, d), path) && path[d] > removed[d]) return path.map((v, i) => (i === d ? v - 1 : v));
  return path;
}

export function afterAdd(path: number[], parent: number[], index: number): number[] {
  const d = parent.length;
  if (path.length > d && within(parent, path) && path[d] >= index) return path.map((v, i) => (i === d ? v + 1 : v));
  return path;
}

export function deletePlan(doc: Doc, paths: number[][]): Planned {
  const targets = topmost(paths);
  if (targets.length === 0) return { refused: 'Select an element to delete.' };
  return {
    label: `deletion of ${count(targets.length, 'element')}`,
    edits: [...targets].reverse().map((p) => ({ op: 'remove', element: p })),
    undo: targets.map((p) => ({ op: 'add', parent: p.slice(0, -1), index: p[p.length - 1], fragment: own(doc, p) })),
    select: [],
  };
}

function allIds(doc: Doc): Set<string> {
  return new Set(idsOf(doc.text, doc.source));
}

function renamed(node: Node, path: number[], rename: Map<string, string>): Node {
  const id = node.attributes.id;
  const attributes = id !== undefined && rename.has(id) ? { ...node.attributes, id: rename.get(id) as string } : node.attributes;
  return { ...node, attributes, path };
}

export function duplicatePlan(doc: Doc, paths: number[][], offsetOf: (path: number[]) => Offset): Planned {
  const targets = topmost(paths);
  if (targets.length === 0) return { refused: 'Select an element to duplicate.' };
  const taken = allIds(doc);
  const edits: Edit[] = [];
  let copies: number[][] = [];
  for (const p of [...targets].reverse()) {
    const parent = p.slice(0, -1);
    const index = p[p.length - 1] + 1;
    const rename = uniqueIds(taken, idsOf(doc.text, element(doc, p)));
    edits.push({ op: 'add', parent, index, fragment: withIds(own(doc, p), rename) });
    copies = copies.map((c) => afterAdd(c, parent, index));
    const copy = [...parent, index];
    edits.push(...moveEdits(renamed(nodeAt(doc.root, p) as Node, copy, rename), offsetOf(p)));
    copies.push(copy);
  }
  copies.sort(compare);
  return { label: `duplicate of ${count(targets.length, 'element')}`, edits, undo: [...copies].reverse().map((c) => ({ op: 'remove', element: c })), select: copies };
}

export function pastePlan(doc: Doc, items: Pasted[]): Planned {
  if (items.length === 0) return { refused: 'Nothing to paste: copy or cut an element first.' };
  const taken = allIds(doc);
  const base = doc.root.children.length;
  const edits: Edit[] = [];
  const select: number[][] = [];
  items.forEach((item, k) => {
    const tree = sourceTree(item.fragment);
    const rename = uniqueIds(taken, tree ? idsOf(item.fragment, tree) : []);
    const path = [base + k];
    edits.push({ op: 'add', parent: [], index: base + k, fragment: withIds(item.fragment, rename) });
    edits.push(...moveEdits(renamed(item.node, path, rename), item.offset));
    select.push(path);
  });
  return { label: `paste of ${count(items.length, 'element')}`, edits, undo: [...select].reverse().map((p) => ({ op: 'remove', element: p })), select };
}

function reordered(order: number[], chosen: Set<number>, how: Order): number[] {
  const others = order.filter((i) => !chosen.has(i));
  const picked = order.filter((i) => chosen.has(i));
  if (how === 'front') return [...others, ...picked];
  if (how === 'back') return [...picked, ...others];
  const next = [...order];
  const range = how === 'forward' ? [...next.keys()].reverse() : [...next.keys()];
  for (const k of range) {
    const j = how === 'forward' ? k + 1 : k - 1;
    if (j < 0 || j >= next.length || !chosen.has(next[k]) || chosen.has(next[j])) continue;
    [next[k], next[j]] = [next[j], next[k]];
  }
  return next;
}

function track(path: number[], edit: Edit): number[] | null {
  if (edit.op === 'remove' && !('attribute' in edit)) return afterRemove(path, edit.element as number[]);
  if (edit.op === 'add') return afterAdd(path, edit.parent as number[], edit.index);
  return path;
}

export function orderPlan(doc: Doc, paths: number[][], how: Order): Planned {
  const targets = topmost(paths);
  if (targets.length === 0) return { refused: 'Select an element to reorder.' };
  const parents = [...new Map(targets.map((t) => [t.slice(0, -1).join('/'), t.slice(0, -1)])).values()].sort((a, b) => a.length - b.length || compare(a, b));
  const edits: Edit[] = [];
  const undoGroups: Edit[][] = [];
  const select: number[][] = [];
  let pending = parents.map((p) => [...p]);
  for (let g = 0; g < parents.length; g++) {
    const original = parents[g];
    const now = pending[g];
    const children = (nodeAt(doc.root, original) as Node).children;
    const chosen = new Set(targets.filter((t) => samePath(t.slice(0, -1), original)).map((t) => t[t.length - 1]));
    const slots = children.map((c, i) => (drawn(c) ? i : -1)).filter((i) => i >= 0);
    const order = reordered(slots, chosen, how);
    const target = children.map((_, i) => i);
    slots.forEach((slot, k) => (target[slot] = order[k]));
    const at = (i: number) => target.indexOf(i);
    const moved = [...chosen].filter((i) => at(i) !== i);
    if (moved.length === 0) {
      select.push(...[...chosen].map((i) => [...now, i]));
      continue;
    }
    const group: Edit[] = [
      ...[...chosen].sort((a, b) => b - a).map((i): Edit => ({ op: 'remove', element: [...now, i] })),
      ...[...chosen].sort((a, b) => at(a) - at(b)).map((i): Edit => ({ op: 'add', parent: now, index: at(i), fragment: own(doc, [...original, i]) })),
    ];
    undoGroups.unshift([
      ...[...chosen].sort((a, b) => at(b) - at(a)).map((i): Edit => ({ op: 'remove', element: [...now, at(i)] })),
      ...[...chosen].sort((a, b) => a - b).map((i): Edit => ({ op: 'add', parent: now, index: i, fragment: own(doc, [...original, i]) })),
    ]);
    for (const edit of group) {
      edits.push(edit);
      pending = pending.map((p, k) => (k > g ? (track(p, edit) ?? p) : p));
      for (let s = 0; s < select.length; s++) select[s] = track(select[s], edit) ?? select[s];
    }
    select.push(...[...chosen].map((i) => [...now, at(i)]));
  }
  if (edits.length === 0) return { refused: `Already ${how === 'front' || how === 'forward' ? 'in front of' : 'behind'} its siblings: nothing to reorder.` };
  return { label: `${how === 'front' ? 'bring to front' : how === 'back' ? 'send to back' : how === 'forward' ? 'bring forward' : 'send backward'} of ${count(targets.length, 'element')}`, edits, undo: undoGroups.flat(), select: select.sort(compare) };
}

export function groupPlan(doc: Doc, paths: number[][]): Planned {
  const targets = topmost(paths);
  if (targets.length === 0) return { refused: 'Select the elements to group.' };
  const parent = targets[0].slice(0, -1);
  if (!targets.every((t) => samePath(t.slice(0, -1), parent))) return { refused: 'Group elements that share one parent: the selection lies in different groups.' };
  const indices = targets.map((t) => t[t.length - 1]);
  const last = indices[indices.length - 1];
  const at = last + 1 - indices.length;
  const sources = targets.map((t) => element(doc, t));
  const outer = indentOf(doc.text, sources[0].span.start);
  const inline = outer === null || sources.some((s) => indentOf(doc.text, s.span.start) === null);
  const nl = newline(doc.text);
  const inner = (outer ?? '') + indentUnit(doc.text, doc.source);
  const fragment = inline
    ? `<g>${sources.map((s) => doc.text.slice(s.span.start, s.span.end)).join('')}</g>`
    : `<g>${nl}${sources.map((s) => inner + reindented(doc.text, s, outer ?? '', inner)).join(nl)}${nl}${outer}</g>`;
  return {
    label: `group of ${count(targets.length, 'element')}`,
    edits: [{ op: 'add', parent, index: last + 1, fragment }, ...[...indices].reverse().map((i): Edit => ({ op: 'remove', element: [...parent, i] }))],
    undo: [...targets.map((t, k): Edit => ({ op: 'add', parent, index: indices[k], fragment: own(doc, t) })), { op: 'remove', element: [...parent, last + 1] }],
    select: [[...parent, at]],
  };
}

export const INHERITED = new Set([
  'fill', 'fill-opacity', 'fill-rule', 'stroke', 'stroke-width', 'stroke-opacity', 'stroke-linecap', 'stroke-linejoin', 'stroke-dasharray',
  'stroke-dashoffset', 'stroke-miterlimit', 'font-family', 'font-size', 'font-weight', 'font-style', 'font-variant', 'font-stretch',
  'text-anchor', 'dominant-baseline', 'letter-spacing', 'word-spacing', 'color', 'visibility', 'paint-order', 'xml:space',
]);
const TRANSLATE = /^\s*translate\(\s*([-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?)(?:\s*,\s*|\s+)?([-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?)?\s*\)\s*$/;

export function cannotUngroup(node: Node): string | null {
  if (node.name !== 'g') return 'Only a group (a g) can be ungrouped.';
  const binding = bindings(node)[0];
  if (binding) return `The group carries ${binding[0]}="${binding[1]}": ungrouping would drop that binding. Keep the group, or move the binding to a child in text first.`;
  if (node.children.length === 0) return 'The group is empty: delete it instead.';
  for (const [name, value] of Object.entries(node.attributes)) {
    if (name === 'id' || INHERITED.has(name)) continue;
    if (name === 'transform') {
      if (!TRANSLATE.test(value)) return `Its transform "${value}" cannot be moved onto the children exactly; only a translate can.`;
      if (node.children.some((c) => UNDRAWN.has(c.name) && c.name !== 'title' && c.name !== 'desc'))
        return `It holds a ${node.children.find((c) => UNDRAWN.has(c.name))?.name} whose coordinates follow the group's transform.`;
      continue;
    }
    return `Its ${name}="${value}" would not apply the same way to each child, so ungrouping would change the drawing.`;
  }
  return null;
}

export function ungroupPlan(doc: Doc, path: number[]): Planned {
  const node = nodeAt(doc.root, path);
  if (!node || path.length === 0) return { refused: 'Select a group to ungroup.' };
  const why = cannotUngroup(node);
  if (why) return { refused: why };
  const parent = path.slice(0, -1);
  const index = path[path.length - 1];
  const group = element(doc, path);
  const outer = indentOf(doc.text, group.span.start);
  const inner = group.children[0] ? indentOf(doc.text, group.children[0].span.start) : null;
  const shift = TRANSLATE.exec(node.attributes.transform ?? '');
  const offset = shift ? { dx: Number(shift[1]), dy: Number(shift[2] ?? 0) } : null;
  const carried = Object.entries(node.attributes).filter(([n]) => INHERITED.has(n));
  const count = group.children.length;
  const edits: Edit[] = [];
  const sets: AttributeEdit[] = [];
  const select: number[][] = [];
  group.children.forEach((child, k) => {
    const fragment = outer !== null && inner !== null ? reindented(doc.text, child, inner, outer) : doc.text.slice(child.span.start, child.span.end);
    edits.push({ op: 'add', parent, index: index + k, fragment });
    const moved = { ...node.children[k], path: [...parent, index + k] };
    if (!drawn(moved)) return;
    select.push(moved.path);
    for (const [name, value] of carried) if (moved.attributes[name] === undefined) sets.push({ op: 'set', element: moved.attributes.id ?? moved.path, attribute: name, value });
    if (offset) sets.push(...moveEdits(moved, offset));
  });
  return {
    label: `ungroup of ${node.attributes.id ? `#${node.attributes.id}` : `g /${path.join('/')}`}`,
    edits: [...edits, { op: 'remove', element: [...parent, index + count] }, ...sets],
    undo: [{ op: 'add', parent, index, fragment: own(doc, path) }, ...group.children.map((_, k): Edit => ({ op: 'remove', element: [...parent, index + count - k] }))],
    select,
  };
}
