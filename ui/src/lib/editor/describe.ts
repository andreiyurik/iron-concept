import { bindings, drawn, number, type Node } from './model';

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
      return a.d ? clipped(a.d.trim().replace(/\s+/g, ' '), 18) : 'no d';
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
