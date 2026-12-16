import { BOLD_EM, FONT_SIZE, REGULAR_EM, textWidth } from './create';
import { boxThrough, IDENTITY, multiply, union, type Box, type Matrix } from './geometry';
import { drawn, type Node } from './model';
import { plainNumber } from './numbers';
import { readPath } from './paths';
import { ownBox } from './resize';

interface Inherited {
  size: number;
  anchor: string;
  bold: boolean;
}

const START: Inherited = { size: FONT_SIZE, anchor: 'start', bold: false };
const NUMBER = String.raw`[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?`;
const TRANSFORM_ITEM = new RegExp(String.raw`^\s*(translate|scale|rotate|skewX|skewY|matrix)\s*\(([^)]*)\)\s*,?`);
const POINT_LIST = new RegExp(String.raw`^\s*${NUMBER}(?:(?:\s*,\s*|\s+)${NUMBER})*\s*$`);

function numbers(text: string): number[] | null {
  const parts = text.trim() === '' ? [] : text.trim().split(/\s*,\s*|\s+/);
  const values = parts.map((p) => plainNumber(p));
  return values.every((v): v is number => v !== null) ? values : null;
}

function itemMatrix(name: string, v: number[]): Matrix | null {
  const rad = (deg: number) => (deg * Math.PI) / 180;
  switch (name) {
    case 'translate':
      return v.length === 1 || v.length === 2 ? { ...IDENTITY, e: v[0], f: v[1] ?? 0 } : null;
    case 'scale':
      return v.length === 1 || v.length === 2 ? { ...IDENTITY, a: v[0], d: v[1] ?? v[0] } : null;
    case 'rotate': {
      if (v.length !== 1 && v.length !== 3) return null;
      const cos = Math.cos(rad(v[0]));
      const sin = Math.sin(rad(v[0]));
      const turn = { a: cos, b: sin, c: -sin, d: cos, e: 0, f: 0 };
      if (v.length === 1) return turn;
      const about = { ...IDENTITY, e: v[1], f: v[2] };
      return multiply(multiply(about, turn), { ...IDENTITY, e: -v[1], f: -v[2] });
    }
    case 'skewX':
      return v.length === 1 ? { ...IDENTITY, c: Math.tan(rad(v[0])) } : null;
    case 'skewY':
      return v.length === 1 ? { ...IDENTITY, b: Math.tan(rad(v[0])) } : null;
    default:
      return v.length === 6 ? { a: v[0], b: v[1], c: v[2], d: v[3], e: v[4], f: v[5] } : null;
  }
}

export function transformMatrix(transform: string | undefined): Matrix | null {
  let rest = transform ?? '';
  let result = IDENTITY;
  while (rest.trim() !== '') {
    const item = TRANSFORM_ITEM.exec(rest);
    const values = item ? numbers(item[2]) : null;
    const matrix = item && values ? itemMatrix(item[1], values) : null;
    if (!item || !matrix) return null;
    result = multiply(result, matrix);
    rest = rest.slice(item[0].length);
  }
  return result;
}

function inheritedFrom(node: Node, from: Inherited): Inherited {
  const size = node.attributes['font-size'] === undefined ? from.size : (plainNumber(node.attributes['font-size'].replace(/px$/, '')) ?? Number.NaN);
  const weight = node.attributes['font-weight'];
  return {
    size,
    anchor: node.attributes['text-anchor'] ?? from.anchor,
    bold: weight === undefined ? from.bold : weight === 'bold' || Number(weight) >= 600,
  };
}

function contentOf(node: Node): string {
  return [node.text, ...node.children.map(contentOf)].join('');
}

function textBox(node: Node, inherited: Inherited): Box | null {
  const x = plainNumber(node.attributes.x);
  const y = plainNumber(node.attributes.y);
  if (x === null || y === null || !(inherited.size > 0)) return null;
  const width = Math.ceil(textWidth(contentOf(node), inherited.bold ? BOLD_EM : REGULAR_EM, inherited.size) / 2) * 2;
  const left = inherited.anchor === 'middle' ? x - width / 2 : inherited.anchor === 'end' ? x - width : x;
  return { x: left, y: y - inherited.size, width, height: inherited.size };
}

function pointsBox(text: string | undefined): Box | null {
  if (text === undefined || !POINT_LIST.test(text)) return null;
  const v = numbers(text);
  if (!v || v.length < 4 || v.length % 2 !== 0) return null;
  const xs = v.filter((_, i) => i % 2 === 0);
  const ys = v.filter((_, i) => i % 2 === 1);
  return { x: Math.min(...xs), y: Math.min(...ys), width: Math.max(...xs) - Math.min(...xs), height: Math.max(...ys) - Math.min(...ys) };
}

function pathBox(d: string | undefined): Box | null {
  const shape = d ? readPath(d) : null;
  if (!shape || shape.curved) return null;
  const xs = shape.points.map((p) => p[0]);
  const ys = shape.points.map((p) => p[1]);
  return { x: Math.min(...xs), y: Math.min(...ys), width: Math.max(...xs) - Math.min(...xs), height: Math.max(...ys) - Math.min(...ys) };
}

function localBox(node: Node, inherited: Inherited): Box | null {
  switch (node.name) {
    case 'text':
    case 'tspan':
      return textBox(node, inherited);
    case 'polygon':
    case 'polyline':
      return pointsBox(node.attributes.points);
    case 'path':
      return pathBox(node.attributes.d);
    case 'g': {
      const boxes = node.children.filter(drawn).map((c) => ownSourceBox(c, inherited));
      return boxes.length > 0 && boxes.every((b): b is Box => b !== null) ? union(boxes) : null;
    }
    default:
      return ownBox(node);
  }
}

function ownSourceBox(node: Node, parent: Inherited): Box | null {
  const inherited = inheritedFrom(node, parent);
  const local = localBox(node, inherited);
  const matrix = transformMatrix(node.attributes.transform);
  return local && matrix ? boxThrough(matrix, local) : null;
}

export function rootSourceBox(root: Node, path: number[]): Box | null {
  if (path.length === 0) return null;
  let at = root;
  let inherited = inheritedFrom(root, START);
  let matrix = IDENTITY;
  for (const i of path.slice(0, -1)) {
    at = at.children[i];
    if (!at) return null;
    const own = transformMatrix(at.attributes.transform);
    if (!own) return null;
    matrix = multiply(matrix, own);
    inherited = inheritedFrom(at, inherited);
  }
  const target = at.children[path[path.length - 1]];
  const box = target ? ownSourceBox(target, inherited) : null;
  return box ? boxThrough(matrix, box) : null;
}

export function sourceBoxes(root: Node, paths: number[][]): Box[] | null {
  const boxes = paths.map((p) => rootSourceBox(root, p));
  return boxes.every((b): b is Box => b !== null) ? boxes : null;
}
