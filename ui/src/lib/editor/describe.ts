import { bindings, drawn, number, type Node } from './model';
import { describePath } from './paths';

export function textOf(node: Node): string {
  return [node.text, ...node.children.map(textOf)].filter(Boolean).join(' ');
}

function clipped(text: string, length = 28): string {
  return text.length > length ? `${text.slice(0, length - 1)}…` : text;
}

function size(node: Node, ...names: string[]): string | null {
  const values = names.map((n) => node.attributes[n]);
  if (values.some((v) => v === undefined)) return null;
  return values.map((v) => (Number.isFinite(Number(v)) ? number(Number(v)) : v)).join(' × ');
}

export function shapeOf(node: Node): string {
  const a = node.attributes;
  switch (node.name) {
    case 'svg':
      return node.children.find((c) => c.name === 'title')?.text ?? 'the page';
    case 'rect':
      return size(node, 'width', 'height') ?? 'rect';
    case 'circle':
      return a.r !== undefined ? `r ${a.r}` : 'circle';
    case 'ellipse':
      return size(node, 'rx', 'ry') ? `r ${size(node, 'rx', 'ry')}` : 'ellipse';
    case 'line':
      return `${a.x1 ?? 0},${a.y1 ?? 0} → ${a.x2 ?? 0},${a.y2 ?? 0}`;
    case 'text':
    case 'tspan': {
      const words = textOf(node);
      return words ? `“${clipped(words, 24)}”` : 'no text';
    }
    case 'g': {
      const n = node.children.filter(drawn).length;
      return `${n} ${n === 1 ? 'child' : 'children'}`;
    }
    case 'path':
      return describePath(a.d);
    case 'polyline':
    case 'polygon': {
      const points = (a.points ?? '').trim().split(/[\s,]+/).filter(Boolean).length / 2;
      return `${Math.floor(points)} points`;
    }
    case 'use':
      return a.href ?? a['xlink:href'] ?? 'use';
    default:
      return node.text ? clipped(node.text) : '';
  }
}

export interface RowText {
  primary: string;
  secondary: string;
  bound: boolean;
}

export function bindingOf(node: Node): string | null {
  return node.attributes['data-iron-tag'] ?? node.attributes['data-iron-quality'] ?? node.attributes['data-iron-command'] ?? null;
}

export function roleOf(node: Node): string {
  const a = node.attributes;
  if (a['data-iron-command']) return `= ${a['data-iron-command-value'] ?? ''}`;
  if (a['data-iron-quality'] && !a['data-iron-tag']) return 'quality';
  const names = bindings(node).map(([n]) => n);
  if (names.some((n) => n.startsWith('data-iron-visible'))) return 'shown when';
  const animated = bindings(node).find(([n]) => n.startsWith('data-iron-animate'));
  if (animated) return animated[1];
  if (a['data-iron-fill']) return 'fill';
  if (a['data-iron-color-map']) return 'colour';
  if (a['data-iron-format']) return 'value';
  if (names.some((n) => n.startsWith('data-iron-class'))) return 'state';
  return '';
}

export function rowText(node: Node): RowText {
  const id = node.attributes.id;
  const binding = bindingOf(node);
  const shape = shapeOf(node);
  if (node.path.length === 0) return { primary: shape, secondary: '', bound: false };
  if (id) return { primary: `#${id}`, secondary: binding ?? shape, bound: binding !== null };
  if (binding) return { primary: binding, secondary: roleOf(node) || shape, bound: true };
  return { primary: shape, secondary: '', bound: false };
}

export function rowLabel(node: Node): string {
  const { primary, secondary } = rowText(node);
  return [node.name, primary, secondary].filter(Boolean).join(' ');
}

const KINDS: Record<string, string> = { rect: 'Rectangle', circle: 'Circle', ellipse: 'Ellipse', line: 'Line', path: 'Path', polyline: 'Polyline', polygon: 'Polygon', use: 'Symbol', text: 'Text', tspan: 'Text', g: 'Group' };

export interface RowName {
  name: string;
  mono: boolean;
}

function pathName(d: string | undefined): string {
  const text = describePath(d);
  if (text.startsWith('line ')) return `Line ${text.slice(7)}`;
  const segments = /^(\d+) segments/.exec(text);
  if (segments) return `Path, ${segments[1] === '1' ? '1 segment' : `${segments[1]} segments`}`;
  return text.startsWith('curve') ? `Curve${text.slice(5)}` : 'Path';
}

export function rowName(node: Node): RowName {
  const a = node.attributes;
  if (node.path.length === 0) return { name: node.children.find((c) => c.name === 'title')?.text || 'Page', mono: false };
  if (a.id) return { name: a.id, mono: true };
  const words = textOf(node);
  if (node.name === 'text' || node.name === 'tspan') return { name: /[\p{L}\p{N}]/u.test(words) ? clipped(words, 32) : 'Text', mono: false };
  if (node.name === 'rect') return { name: `Rectangle ${size(node, 'width', 'height') ?? ''}`.trim(), mono: false };
  if (node.name === 'circle') return { name: a.r === undefined ? 'Circle' : `Circle r ${a.r}`, mono: false };
  if (node.name === 'path') return { name: pathName(a.d), mono: false };
  if (node.name === 'polyline' || node.name === 'polygon') {
    const segments = Math.max(0, Math.floor((a.points ?? '').trim().split(/[\s,]+/).filter(Boolean).length / 2) - (node.name === 'polyline' ? 1 : 0));
    return { name: `${node.name === 'polyline' ? 'Polyline' : 'Polygon'}, ${segments} ${segments === 1 ? 'segment' : 'segments'}`, mono: false };
  }
  if (node.name === 'g') return { name: `Group of ${node.children.filter(drawn).length}`, mono: false };
  return { name: KINDS[node.name] ?? node.name, mono: false };
}

export function binding(node: Node): { last: string; full: string } | null {
  const full = bindingOf(node);
  return full === null ? null : { last: full.split('.').at(-1) ?? full, full };
}
