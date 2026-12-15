export type Address = string | number[];

export interface Node {
  name: string;
  attributes: Record<string, string>;
  children: Node[];
  path: number[];
  text: string;
}

export type Edit =
  | { op: 'set'; element: Address; attribute: string; value: string }
  | { op: 'remove'; element: Address; attribute: string };

export interface Offset {
  dx: number;
  dy: number;
}

const OWN_POSITION: Record<string, string[][]> = {
  rect: [['x', 'y']],
  text: [['x', 'y']],
  tspan: [['x', 'y']],
  use: [['x', 'y']],
  circle: [['cx', 'cy']],
  ellipse: [['cx', 'cy']],
  line: [
    ['x1', 'y1'],
    ['x2', 'y2'],
  ],
};
const TRANSLATED = new Set(['g', 'path', 'polyline', 'polygon']);
const UNDRAWN = new Set(['title', 'desc', 'defs', 'linearGradient', 'radialGradient', 'stop', 'clipPath']);
const NUMBER = /[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?/g;
const NUMBER_LIST = /^\s*[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?(?:(?:\s*,\s*|\s+)[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?)*\s*$/;
const LEADING_TRANSLATE = /^\s*translate\(\s*([-+.\deE]+)(?:\s*,\s*|\s+)?([-+.\deE]+)?\s*\)/;

export function readTree(element: Element, path: number[] = []): Node {
  const children = [...element.children].map((child, i) => readTree(child, [...path, i]));
  const own = [...element.childNodes].filter((n) => n.nodeType === 3).map((n) => n.textContent ?? '');
  return {
    name: element.localName,
    attributes: Object.fromEntries([...element.attributes].map((a) => [a.name, a.value])),
    children,
    path,
    text: own.join('').trim(),
  };
}

export function key(path: number[]): string {
  return path.join('/');
}

export function nodeAt(root: Node, path: number[]): Node | undefined {
  let node: Node | undefined = root;
  for (const i of path) node = node?.children[i];
  return node;
}

export function addressOf(node: Node): Address {
  return node.attributes.id ?? node.path;
}

export function bindEdit(node: Node, tag: string): Edit {
  return { op: 'set', element: addressOf(node), attribute: 'data-iron-tag', value: tag };
}

export function same(a: number[] | null, b: number[] | null): boolean {
  return a !== null && b !== null && key(a) === key(b);
}

export function describeNode(node: Node): string {
  return `${node.name} ${addressLabel(node)}`;
}

export function addressLabel(node: Node): string {
  return node.attributes.id ? `#${node.attributes.id}` : `/${node.path.join('/')}`;
}

export function drawn(node: Node): boolean {
  return !UNDRAWN.has(node.name);
}

export function flatten(root: Node): Node[] {
  const out: Node[] = [];
  const walk = (node: Node) => {
    if (!drawn(node)) return;
    out.push(node);
    node.children.forEach(walk);
  };
  walk(root);
  return out;
}

export function bindings(node: Node): [string, string][] {
  return Object.entries(node.attributes).filter(([name]) => name.startsWith('data-iron-'));
}

export function textOf(node: Node): string {
  return [node.text, ...node.children.map(textOf)].filter(Boolean).join(' ');
}

export function label(node: Node): string {
  if (node.path.length === 0) return node.children.find((c) => c.name === 'title')?.text ?? '';
  const words = textOf(node);
  return node.attributes['data-iron-tag'] ?? node.attributes['data-iron-quality'] ?? (words.length > 28 ? `${words.slice(0, 27)}…` : words);
}

export function inverse(root: Node, edits: Edit[]): Edit[] {
  const seen = new Map<string, Record<string, string>>();
  const attributesOf = (address: Address) => {
    const id = typeof address === 'string' ? address : key(address);
    if (!seen.has(id)) {
      const node = typeof address === 'string' ? findById(root, address) : nodeAt(root, address);
      seen.set(id, { ...(node?.attributes ?? {}) });
    }
    return seen.get(id) as Record<string, string>;
  };
  const undo: Edit[] = [];
  for (const edit of edits) {
    const attributes = attributesOf(edit.element);
    const before = attributes[edit.attribute];
    undo.unshift(
      before === undefined
        ? { op: 'remove', element: edit.element, attribute: edit.attribute }
        : { op: 'set', element: edit.element, attribute: edit.attribute, value: before },
    );
    if (edit.op === 'set') attributes[edit.attribute] = edit.value;
    else delete attributes[edit.attribute];
  }
  return undo;
}

export interface Served {
  generation: number;
  config: string;
}

export function stillServes(dev: { generation: number; config: string; status: string }, served: Served | null): boolean {
  if (dev.status !== 'ok' || served === null) return false;
  return dev.generation < served.generation || (dev.generation === served.generation && dev.config === served.config);
}

export interface AttributeChange {
  path: number[];
  attribute: string;
  value: string | null;
}

const REDRAWN_BY_THE_MIMIC = /^(data-iron-.*|id|class|style|aria-label|role|tabindex)$/;
const FILL = 'data-iron-fill';

function withAttribute(node: Node, path: number[], change: AttributeChange, depth = 0): Node {
  if (depth === path.length) {
    const attributes = { ...node.attributes };
    if (change.value === null) delete attributes[change.attribute];
    else attributes[change.attribute] = change.value;
    return { ...node, attributes };
  }
  const children = node.children.slice();
  children[path[depth]] = withAttribute(children[path[depth]], path, change, depth + 1);
  return { ...node, children };
}

export function patchOf(root: Node, edits: Edit[]): { tree: Node; changes: AttributeChange[] } | null {
  let tree = root;
  const changes: AttributeChange[] = [];
  for (const edit of edits) {
    const node = typeof edit.element === 'string' ? findById(tree, edit.element) : nodeAt(tree, edit.element);
    if (!node || REDRAWN_BY_THE_MIMIC.test(edit.attribute) || node.attributes[FILL] !== undefined) return null;
    const change = { path: node.path, attribute: edit.attribute, value: edit.op === 'set' ? edit.value : null };
    tree = withAttribute(tree, node.path, change);
    changes.push(change);
  }
  return { tree, changes };
}

export function sameTree(a: Node, b: Node): boolean {
  const names = Object.keys(a.attributes);
  return (
    a.name === b.name &&
    a.text === b.text &&
    key(a.path) === key(b.path) &&
    names.length === Object.keys(b.attributes).length &&
    names.every((n) => a.attributes[n] === b.attributes[n]) &&
    a.children.length === b.children.length &&
    a.children.every((child, i) => sameTree(child, b.children[i]))
  );
}

function findById(node: Node, id: string): Node | undefined {
  if (node.attributes.id === id) return node;
  for (const child of node.children) {
    const found = findById(child, id);
    if (found) return found;
  }
  return undefined;
}

const PLAIN = new Intl.NumberFormat('en-US', { useGrouping: false, maximumFractionDigits: 3 });

export function number(value: number): string {
  const text = PLAIN.format(value);
  return text === '-0' ? '0' : text;
}

export function countOf(node: Node): number {
  return node.children.reduce((n, child) => n + countOf(child), 1);
}

export function shifted(value: string | undefined, by: number): string | null {
  if (value === undefined) return number(by);
  if (!NUMBER_LIST.test(value)) return null;
  return value.replace(NUMBER, (n) => number(Number(n) + by));
}

export function translated(transform: string | undefined, { dx, dy }: Offset): string {
  const leading = transform?.match(LEADING_TRANSLATE);
  if (!transform || !transform.trim()) return `translate(${number(dx)} ${number(dy)})`;
  if (!leading) return `translate(${number(dx)} ${number(dy)}) ${transform.trim()}`;
  const [whole, x, y = '0'] = leading;
  const rest = transform.slice(whole.length);
  return `translate(${number(Number(x) + dx)} ${number(Number(y) + dy)})${rest}`;
}

export function movable(node: Node): boolean {
  return node.path.length > 0 && (node.name in OWN_POSITION || TRANSLATED.has(node.name));
}

export function moveEdits(node: Node, moved: Offset): Edit[] {
  const offset = { dx: Number(number(moved.dx)), dy: Number(number(moved.dy)) };
  if (!movable(node) || (offset.dx === 0 && offset.dy === 0)) return [];
  const element = addressOf(node);
  const changes = (attribute: string, value: string): Edit[] =>
    node.attributes[attribute] === value || (node.attributes[attribute] === undefined && Number(value) === 0) ? [] : [{ op: 'set', element, attribute, value }];
  const own = node.attributes.transform === undefined ? OWN_POSITION[node.name] : undefined;
  const pairs = (own ?? []).flatMap(([ax, ay]) => [
    [ax, offset.dx],
    [ay, offset.dy],
  ] as const).filter(([, by]) => by !== 0);
  const values = pairs.map(([attribute, by]) => [attribute, shifted(node.attributes[attribute], by)] as const);
  if (own && values.every(([, value]) => value !== null)) return values.flatMap(([attribute, value]) => changes(attribute, value as string));
  return changes('transform', translated(node.attributes.transform, offset));
}

export function geometry(node: Node): [string, string][] {
  const names = [...(OWN_POSITION[node.name]?.flat() ?? []), 'width', 'height', 'r', 'rx', 'ry', 'transform'];
  return names.filter((n) => node.attributes[n] !== undefined).map((n) => [n, node.attributes[n]]);
}

export function matches(haystack: string, query: string): boolean {
  const text = haystack.toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((word) => text.includes(word));
}

export function position(node: Node, offset: Offset | null): [string, string][] {
  const after = new Map(offset ? moveEdits(node, offset).flatMap((e) => (e.op === 'set' ? [[e.attribute, e.value] as const] : [])) : []);
  const own = OWN_POSITION[node.name];
  const names = !own || node.attributes.transform !== undefined || after.has('transform') ? ['transform'] : own.flat();
  return names.map((n) => [n, after.get(n) ?? node.attributes[n] ?? (n === 'transform' ? 'none' : '0')]);
}

export function viewBoxOf(root: Node): [number, number, number, number] {
  const box = (root.attributes.viewBox ?? '').split(/[\s,]+/).filter(Boolean).map(Number);
  if (box.length === 4 && box.every(Number.isFinite) && box[2] > 0 && box[3] > 0) return box as [number, number, number, number];
  const width = Number.parseFloat(root.attributes.width ?? '');
  const height = Number.parseFloat(root.attributes.height ?? '');
  return [0, 0, width > 0 ? width : 100, height > 0 ? height : 100];
}
