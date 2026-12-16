import { axisAligned, boxThrough, invert, through, type Box, type Matrix, type Point } from './geometry';
import { addressOf, type AttributeEdit, type Node } from './model';
import { number, plainNumber } from './numbers';

export type Handle = 'nw' | 'n' | 'ne' | 'e' | 'se' | 's' | 'sw' | 'w';
export const HANDLES: Handle[] = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'];
export const CURSORS: Record<Handle, string> = { nw: 'nwse-resize', se: 'nwse-resize', ne: 'nesw-resize', sw: 'nesw-resize', n: 'ns-resize', s: 'ns-resize', e: 'ew-resize', w: 'ew-resize' };

const OWN_SIZE: Record<string, string[]> = {
  rect: ['x', 'y', 'width', 'height'],
  circle: ['cx', 'cy', 'r'],
  ellipse: ['cx', 'cy', 'rx', 'ry'],
  line: ['x1', 'y1', 'x2', 'y2'],
};
const POSITIONAL = new Set(['x', 'y', 'cx', 'cy', 'x1', 'y1', 'x2', 'y2']);

export function sizeAttributes(node: Node): string[] | undefined {
  return OWN_SIZE[node.name];
}

function value(node: Node, name: string): number | null {
  const text = node.attributes[name];
  if (text === undefined) return POSITIONAL.has(name) ? 0 : null;
  return plainNumber(text);
}

export function ownBox(node: Node): Box | null {
  const names = OWN_SIZE[node.name];
  const v = names?.map((n) => value(node, n));
  if (!v || v.some((n) => n === null)) return null;
  const [a, b, c, d] = v as number[];
  switch (node.name) {
    case 'rect':
      return { x: a, y: b, width: c, height: d };
    case 'circle':
      return { x: a - c, y: b - c, width: 2 * c, height: 2 * c };
    case 'ellipse':
      return { x: a - c, y: b - d, width: 2 * c, height: 2 * d };
    default:
      return { x: Math.min(a, c), y: Math.min(b, d), width: Math.abs(c - a), height: Math.abs(d - b) };
  }
}

const WHY: Record<string, string> = {
  text: 'A text is sized by its font-size, which this phase does not edit: move it instead.',
  tspan: 'A text is sized by its font-size, which this phase does not edit: move it instead.',
  g: 'A group would be resized by a scale() transform, a later decision: resize its shapes one at a time.',
  path: 'A path is sized by the points of its d, which the editor does not rewrite: move it here, reshape it in Inkscape or a text editor.',
  polygon: 'A polygon is sized by its points, which the editor does not rewrite: move it here, reshape it in Inkscape or a text editor.',
  polyline: 'A polyline is sized by its points, which the editor does not rewrite: move it here, reshape it in Inkscape or a text editor.',
};

export function cannotResize(node: Node, toRoot: Matrix | null): string | null {
  const names = OWN_SIZE[node.name];
  if (!names) return WHY[node.name] ?? `A ${node.name} has no size attributes of its own to resize.`;
  const bad = names.find((n) => value(node, n) === null);
  if (bad) return `Its ${bad} is ${node.attributes[bad] === undefined ? 'missing' : `"${node.attributes[bad]}", not a plain number`}: set it in text first.`;
  const flat = names.find((n) => !POSITIONAL.has(n) && (value(node, n) as number) <= 0);
  if (flat) return `Its ${flat} is ${node.attributes[flat]}, which draws nothing: type a size above 0 in the field below first.`;
  if (!toRoot || !axisAligned(toRoot)) return 'It is rotated, skewed, or mirrored: handles would not follow its edges.';
  return null;
}

export interface ResizeOptions {
  proportional: boolean;
  fromCentre: boolean;
  min: number;
}

function sides(handle: Handle): { w: boolean; e: boolean; n: boolean; s: boolean } {
  return { w: handle.includes('w'), e: handle.includes('e'), n: handle.startsWith('n'), s: handle.startsWith('s') };
}

function axis(start: number, size: number, low: boolean, high: boolean, at: number, centre: boolean, min: number): [number, number] {
  if (!low && !high) return [start, start + size];
  const middle = start + size / 2;
  let a = start;
  let b = start + size;
  if (centre) {
    const half = Math.max(min / 2, Math.abs(at - middle));
    return [middle - half, middle + half];
  }
  if (low) a = Math.min(at, b - min);
  if (high) b = Math.max(at, a + min);
  return [a, b];
}

export function resizedBox(from: Box, handle: Handle, at: Point, options: ResizeOptions): Box {
  const side = sides(handle);
  const [left, right] = axis(from.x, from.width, side.w, side.e, at.x, options.fromCentre, from.width > 0 ? options.min : 0);
  const [top, bottom] = axis(from.y, from.height, side.n, side.s, at.y, options.fromCentre, from.height > 0 ? options.min : 0);
  let box = { x: left, y: top, width: right - left, height: bottom - top };
  if (options.proportional && from.width > 0 && from.height > 0) box = proportional(from, box, side, options.fromCentre);
  return box;
}

function proportional(from: Box, box: Box, side: ReturnType<typeof sides>, centre: boolean): Box {
  const horizontal = side.w || side.e;
  const vertical = side.n || side.s;
  const sx = box.width / from.width;
  const sy = box.height / from.height;
  const k = horizontal && vertical ? Math.max(sx, sy) : horizontal ? sx : sy;
  const width = from.width * k;
  const height = from.height * k;
  const x = centre || !horizontal ? from.x + (from.width - width) / 2 : side.w ? from.x + from.width - width : from.x;
  const y = centre || !vertical ? from.y + (from.height - height) / 2 : side.n ? from.y + from.height - height : from.y;
  return { x, y, width, height };
}

function mapping(from: Box, to: Box): (p: Point) => Point {
  const sx = from.width > 0 ? to.width / from.width : 1;
  const sy = from.height > 0 ? to.height / from.height : 1;
  return (p) => ({ x: to.x + (p.x - from.x) * sx, y: to.y + (p.y - from.y) * sy });
}

function sets(node: Node, values: [string, number][]): AttributeEdit[] {
  const element = addressOf(node);
  return values.flatMap(([attribute, v]) => {
    const text = number(v);
    const now = node.attributes[attribute] ?? (POSITIONAL.has(attribute) ? '0' : undefined);
    return now !== undefined && now.trim() === text ? [] : [{ op: 'set' as const, element, attribute, value: text }];
  });
}

export function scaleEdits(node: Node, toRoot: Matrix, from: Box, to: Box): AttributeEdit[] {
  const local = ownBox(node);
  const back = invert(toRoot);
  if (!local || !back) return [];
  const map = mapping(from, to);
  const step = (p: Point) => through(back, map(through(toRoot, p)));
  if (node.name === 'line') {
    const [x1, y1, x2, y2] = OWN_SIZE.line.map((n) => value(node, n) as number);
    const a = step({ x: x1, y: y1 });
    const b = step({ x: x2, y: y2 });
    return sets(node, [['x1', a.x], ['y1', a.y], ['x2', b.x], ['y2', b.y]]);
  }
  const root = boxThrough(toRoot, local);
  const a = map({ x: root.x, y: root.y });
  const b = map({ x: root.x + root.width, y: root.y + root.height });
  const next = boxThrough(back, { x: a.x, y: a.y, width: b.x - a.x, height: b.y - a.y });
  const cx = next.x + next.width / 2;
  const cy = next.y + next.height / 2;
  if (node.name === 'rect') return sets(node, [['x', next.x], ['y', next.y], ['width', next.width], ['height', next.height]]);
  if (node.name === 'ellipse') return sets(node, [['cx', cx], ['cy', cy], ['rx', next.width / 2], ['ry', next.height / 2]]);
  return sets(node, [['cx', cx], ['cy', cy], ['r', Math.min(next.width, next.height) / 2]]);
}

export function lineEndEdits(node: Node, end: 1 | 2, at: Point): AttributeEdit[] {
  return sets(node, [[`x${end}`, at.x], [`y${end}`, at.y]]);
}

export function lineEnds(node: Node): [Point, Point] | null {
  const v = OWN_SIZE.line.map((n) => value(node, n));
  if (node.name !== 'line' || v.some((n) => n === null)) return null;
  const [x1, y1, x2, y2] = v as number[];
  return [
    { x: x1, y: y1 },
    { x: x2, y: y2 },
  ];
}

export function forcedProportional(nodes: Node[]): boolean {
  return nodes.some((n) => n.name === 'circle');
}
