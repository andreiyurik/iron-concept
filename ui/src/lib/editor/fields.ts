import type { Offset } from './geometry';
import { moveEdits, OWN_POSITION, type Node } from './model';
import { LEADING_TRANSLATE, number, PLAIN_NUMBER } from './numbers';
import { sizeAttributes } from './resize';

export function position(node: Node, offset: Offset | null): [string, string][] {
  const after = new Map(offset ? moveEdits(node, offset).flatMap((e) => (e.op === 'set' ? [[e.attribute, e.value] as const] : [])) : []);
  const own = OWN_POSITION[node.name];
  const names = !own || node.attributes.transform !== undefined || after.has('transform') ? ['transform'] : own.flat();
  return names.map((n) => [n, after.get(n) ?? node.attributes[n] ?? (n === 'transform' ? 'none' : '0')]);
}

const AXIS_NAMES: Record<string, string> = { cx: 'x', cy: 'y' };

export function readoutOf(shown: [string, string][]): string {
  if (shown.length === 1 && shown[0][0] === 'transform') {
    const translation = LEADING_TRANSLATE.exec(shown[0][1]);
    return `x ${translation ? number(Number(translation[1])) : '0'}  y ${translation?.[2] ? number(Number(translation[2])) : '0'}`;
  }
  return shown.map(([name, value]) => `${AXIS_NAMES[name] ?? name} ${value}`).join('  ');
}

export interface Field {
  name: string;
  value: string;
  mixed: boolean;
  positive: boolean;
}

const POSITIVE = new Set(['width', 'height', 'r', 'rx', 'ry']);

export function ownFields(node: Node): string[] {
  if (node.attributes.transform !== undefined) return [];
  return sizeAttributes(node) ?? OWN_POSITION[node.name]?.flat() ?? [];
}

export function sharedFields(nodes: Node[]): Field[] {
  if (nodes.length === 0) return [];
  const names = nodes.map(ownFields).reduce((a, b) => a.filter((n) => b.includes(n)));
  return names.map((name) => {
    const values = nodes.map((n) => n.attributes[name] ?? (POSITIVE.has(name) ? '' : '0'));
    return { name, value: values[0], mixed: values.some((v) => v !== values[0]), positive: POSITIVE.has(name) };
  });
}

export function parsed(text: string, positive: boolean): number | string {
  const trimmed = text.trim();
  if (!PLAIN_NUMBER.test(trimmed)) return 'a plain number, such as 40 or 12.5';
  const value = Number(trimmed);
  if (!Number.isFinite(value)) return 'a finite number';
  if (positive && value <= 0) return 'a number above 0';
  return Number(number(value));
}
