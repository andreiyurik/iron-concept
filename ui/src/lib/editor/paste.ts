import { boxThrough, invert, type Box, type Matrix, type Offset } from './geometry';
import { moveEdits, nodeAt, type Edit, type Node } from './model';
import { referencePattern } from './numbers';
import { idsOf, indentOf, indentUnit, reindented, sourceAt, sourceTree, uniqueIds, withIds, type SourceElement } from './source';
import { afterAdd, exactly, INHERITED, type Doc, type Planned } from './structure';

const TEXT_ONLY = /^(font-.*|text-anchor|dominant-baseline|letter-spacing|word-spacing)$/;

export interface Clipped {
  fragment: string;
  node: Node;
  box: Box;
  parent: Matrix;
  inherited: Record<string, string>;
}

export interface Clip {
  mimic: string;
  items: Clipped[];
  defs: Record<string, string>;
  missing: string[];
  pastes: number;
}

export function inheritedAt(root: Node, path: number[]): Record<string, string> {
  const out: Record<string, string> = {};
  for (let n = path.length; n >= 0; n--) {
    const node = nodeAt(root, path.slice(0, n));
    for (const [name, value] of Object.entries(node?.attributes ?? {})) if (INHERITED.has(name) && !(name in out)) out[name] = value;
  }
  return out;
}

function referencesOf(fragment: string): string[] {
  const tree = sourceTree(fragment);
  const found: string[] = [];
  const walk = (e: SourceElement) => {
    for (const a of e.attributes) for (const m of fragment.slice(a.value.start, a.value.end).matchAll(referencePattern(a.name))) found.push(m[2]);
    e.children.forEach(walk);
  };
  if (tree) walk(tree);
  const own = new Set(tree ? idsOf(fragment, tree) : []);
  return [...new Set(found)].filter((id) => !own.has(id));
}

function byId(doc: Doc, id: string): string | null {
  const walk = (e: SourceElement): SourceElement | null => {
    for (const c of e.children) {
      const own = c.attributes.find((a) => a.name === 'id');
      if (own && doc.text.slice(own.value.start, own.value.end) === id) return c;
      const deeper = walk(c);
      if (deeper) return deeper;
    }
    return null;
  };
  const found = walk(doc.source);
  return found ? doc.text.slice(found.span.start, found.span.end) : null;
}

export function definitions(doc: Doc, fragments: string[]): { defs: Record<string, string>; missing: string[] } {
  const defs: Record<string, string> = {};
  const missing: string[] = [];
  const queue = fragments.flatMap(referencesOf);
  while (queue.length > 0) {
    const id = queue.shift() as string;
    if (id in defs || missing.includes(id)) continue;
    const text = byId(doc, id);
    if (text === null) missing.push(id);
    else {
      defs[id] = text;
      queue.push(...referencesOf(text));
    }
  }
  return { defs, missing };
}

export function offsetsInto(items: Clipped[], by: Offset, into: Matrix): Offset[] {
  const back = invert(into);
  return items.map((item) => {
    const own = invert(item.parent);
    const local = own ? boxThrough(own, item.box) : item.box;
    const target = back ? boxThrough(back, { ...item.box, x: item.box.x + by.dx, y: item.box.y + by.dy }) : item.box;
    return { dx: target.x - local.x, dy: target.y - local.y };
  });
}

function childIndent(doc: Doc, into: number[]): string | null {
  const parent = sourceAt(doc.source, into);
  const last = parent?.children.at(-1);
  if (last) return indentOf(doc.text, last.span.start);
  const own = parent && into.length > 0 ? indentOf(doc.text, parent.span.start) : '';
  return own === null || own === undefined ? null : own + indentUnit(doc.text, doc.source);
}

function placed(fragment: string, indent: string | null): string {
  const root = sourceTree(fragment);
  return root && indent ? reindented(fragment, root, '', indent) : fragment;
}

export function pastePlan(doc: Doc, clip: Clip, offsets: Offset[], into: number[]): Planned {
  if (clip.items.length === 0) return { refused: 'Nothing to paste: copy or cut an element first.' };
  if (clip.missing.length > 0) return { refused: `It refers to ${clip.missing.map((id) => `#${id}`).join(', ')}, which its own mimic does not have: nothing is pasted with a dangling reference.` };
  const taken = new Set(idsOf(doc.text, doc.source));
  const needed = Object.entries(clip.defs).filter(([id, text]) => byId(doc, id) !== text);
  const rename = uniqueIds(taken, needed.map(([id]) => id));
  for (const [id, next] of uniqueIds(taken, clip.items.flatMap((i) => (sourceTree(i.fragment) ? idsOf(i.fragment, sourceTree(i.fragment) as SourceElement) : [])))) rename.set(id, next);
  const edits: Edit[] = [];
  let parent = into;
  if (needed.length > 0) {
    const holder = doc.root.children.find((c) => c.name === 'defs');
    if (holder) needed.forEach(([, text], k) => edits.push({ op: 'add', parent: holder.path, index: holder.children.length + k, fragment: withIds(text, rename) }));
    else {
      const at = doc.root.children.findIndex((c) => c.name === 'title') + 1;
      edits.push({ op: 'add', parent: [], index: at, fragment: `<defs>${needed.map(([, text]) => withIds(text, rename)).join('')}</defs>` });
      parent = afterAdd(parent, [], at);
    }
  }
  const target = nodeAt(doc.root, into) ?? doc.root;
  const base = target.children.length + (parent.length === 0 && needed.length > 0 && !doc.root.children.some((c) => c.name === 'defs') ? 1 : 0);
  const context = inheritedAt(doc.root, into);
  const select: number[][] = [];
  const drift = new Set<string>();
  const indent = childIndent(doc, into);
  clip.items.forEach((item, k) => {
    const path = [...parent, base + k];
    const id = item.node.attributes.id;
    const node = { ...item.node, path, attributes: id && rename.has(id) ? { ...item.node.attributes, id: rename.get(id) as string } : item.node.attributes };
    edits.push({ op: 'add', parent, index: base + k, fragment: withIds(placed(item.fragment, indent), rename) });
    const matters = (name: string) => !TEXT_ONLY.test(name) || /<(text|tspan)\b/.test(item.fragment);
    for (const [name, value] of Object.entries(item.inherited))
      if (matters(name) && item.node.attributes[name] === undefined && context[name] !== value) edits.push({ op: 'set', element: node.attributes.id ?? path, attribute: name, value });
    for (const name of Object.keys(context)) if (matters(name) && !(name in item.inherited) && item.node.attributes[name] === undefined) drift.add(name);
    edits.push(...moveEdits(node, offsets[k]));
    select.push(path);
  });
  const planned = exactly(doc, `paste of ${clip.items.length === 1 ? '1 element' : `${clip.items.length} elements`}`, edits, select);
  if ('refused' in planned || drift.size === 0) return planned;
  return { ...planned, note: `Pasted; it now inherits ${[...drift].join(', ')} from where it went, which it did not have where it came from.` };
}
