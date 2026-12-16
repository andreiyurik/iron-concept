import { tagLabel } from '../display';
import type { CommandDefinition, TagInfo } from '../types';
import { COMMAND, COMMAND_VALUE, FORMAT, QUALITY, switchAttribute, TAG } from './bindings';
import { defaultFormat, widest } from './format';
import type { Box, Point } from './geometry';
import { number, type Node } from './model';
import { indentOf, indentUnit, newline, uniqueIds, idsOf } from './source';
import type { Doc } from './structure';

export type Shape = 'text' | 'rect' | 'ellipse' | 'line';

export const SHAPES: Shape[] = ['text', 'rect', 'ellipse', 'line'];

export interface Layout {
  taken: Set<string>;
  outer: string;
  inner: string;
  newline: string;
  font: boolean;
  step: number;
}

export interface Made {
  fragment: string;
  id: string | null;
  what: string;
  width: number;
  height: number;
}

export const FONT_SIZE = 14;
export const ROW = 20;
export const BASELINE = 15;
export const REGULAR_EM = 0.56;
export const BOLD_EM = 0.62;
const GAP = 24;
const LAMP_LEAD = 20;
const ROW_WIDTH = 240;
const ROW_WIDTH_STEP = 40;
const BUTTON = { width: 90, height: 40, radius: 6 };
export const FACE = '#f3f4f6';
export const FACE_INK = '#111827';
export const INK = 'currentColor';

export const SHAPE_DEFAULT: Record<Shape, { width: number; height: number }> = {
  text: { width: 0, height: 0 },
  rect: { width: 80, height: 40 },
  ellipse: { width: 80, height: 40 },
  line: { width: 80, height: 0 },
};

function quoted(value: string): string {
  return value.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/"/g, '&quot;');
}

function content(value: string): string {
  return value.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
}

function attributes(pairs: [string, string | number | null][]): string {
  return pairs
    .filter((p): p is [string, string | number] => p[1] !== null)
    .map(([n, v]) => ` ${n}="${quoted(typeof v === 'number' ? number(v) : v)}"`)
    .join('');
}

function fontOf(node: Node | undefined): boolean {
  return node !== undefined && node.attributes['font-family'] !== undefined && node.attributes['font-size'] !== undefined;
}

export function layoutOf(doc: Doc, step: number): Layout {
  const children = doc.source.children;
  const sibling = children.at(-1) ?? null;
  const outer = (sibling && indentOf(doc.text, sibling.span.start)) ?? '  ';
  return {
    taken: new Set(idsOf(doc.text, doc.source)),
    outer,
    inner: outer + indentUnit(doc.text, doc.source),
    newline: newline(doc.text),
    font: !fontOf(doc.root),
    step: step > 0 ? step : 1,
  };
}

export function snapped(at: Point, step: number): Point {
  const s = step > 0 ? step : 1;
  return { x: Math.round(at.x / s) * s, y: Math.round(at.y / s) * s };
}

export function idFor(path: string, taken: Set<string>): string {
  const stem = path.replace(/[^A-Za-z0-9_-]+/g, '_').replace(/^([^A-Za-z_])/, '_$1') || 'element';
  return uniqueIds(taken, [stem]).get(stem) ?? stem;
}

export function textWidth(text: string, em = REGULAR_EM, size = FONT_SIZE): number {
  return [...text].length * em * size;
}

function ceilTo(value: number, step: number): number {
  return Math.ceil(value / step) * step;
}

function group(layout: Layout, head: [string, string | number | null][], children: string[]): string {
  const font: [string, string | number | null][] = layout.font
    ? [
        ['font-family', 'sans-serif'],
        ['font-size', FONT_SIZE],
      ]
    : [];
  const nl = layout.newline;
  return `<g${attributes([...head, ...font])}>${nl}${children.map((c) => layout.inner + c).join(nl)}${nl}${layout.outer}</g>`;
}

function rowWidth(label: string, right: string, step: number, lead = 0): number {
  return Math.max(ROW_WIDTH, ceilTo(ceilTo(lead + textWidth(label) + GAP + textWidth(right, BOLD_EM), ROW_WIDTH_STEP), step));
}

export function tagElement(tag: TagInfo, at: Point, layout: Layout): Made {
  const id = idFor(tag.path, layout.taken);
  const label = tagLabel(tag.path);
  const { x, y } = at;
  const baseline = y + BASELINE;
  if (tag.type === 'bool') {
    const width = rowWidth(label, 'UNCERTAIN', layout.step, LAMP_LEAD);
    const lamp = `<circle${attributes([
      [TAG, tag.path],
      [switchAttribute('class', 'true'), 'state-on'],
      [switchAttribute('class', 'false'), 'state-off'],
      ['cx', x + 7],
      ['cy', y + ROW / 2],
      ['r', 6],
      ['stroke', INK],
      ['stroke-width', 1.5],
    ])}/>`;
    const name = `<text${attributes([
      ['x', x + LAMP_LEAD],
      ['y', baseline],
    ])}>${content(label)}</text>`;
    const quality = `<text${attributes([
      [QUALITY, tag.path],
      ['x', x + width],
      ['y', baseline],
      ['text-anchor', 'end'],
    ])}>NO VALUE</text>`;
    return { fragment: group(layout, [['id', id]], [lamp, name, quality]), id, what: `state indicator #${id}`, width, height: ROW };
  }
  const format = defaultFormat(tag);
  const width = rowWidth(label, widest(format, tag), layout.step);
  const name = `<text${attributes([
    ['x', x],
    ['y', baseline],
  ])}>${content(label)}</text>`;
  const value = `<text${attributes([
    [TAG, tag.path],
    [FORMAT, format],
    ['x', x + width],
    ['y', baseline],
    ['text-anchor', 'end'],
    ['font-weight', 'bold'],
  ])}>--</text>`;
  return { fragment: group(layout, [['id', id]], [name, value]), id, what: `value text #${id}`, width, height: ROW };
}

export function buttonLabel(command: CommandDefinition, value: string): string {
  const name = tagLabel(command.command).toUpperCase();
  if (command.type === 'bool') return value === 'false' ? `${name} OFF` : name;
  return `${name} ${value}`;
}

export function commandButton(command: CommandDefinition, value: string, at: Point, layout: Layout): Made {
  const id = idFor(command.command, layout.taken);
  const label = buttonLabel(command, value);
  const width = Math.max(BUTTON.width, ceilTo(textWidth(label, BOLD_EM) + 30, layout.step));
  const face = `<rect${attributes([
    ['x', at.x],
    ['y', at.y],
    ['width', width],
    ['height', BUTTON.height],
    ['rx', BUTTON.radius],
    ['fill', FACE],
    ['stroke', INK],
    ['stroke-width', 2],
  ])}/>`;
  const text = `<text${attributes([
    ['x', at.x + Math.floor(width / 2)],
    ['y', at.y + 26],
    ['text-anchor', 'middle'],
    ['font-weight', 'bold'],
    ['fill', FACE_INK],
  ])}>${content(label)}</text>`;
  return {
    fragment: group(
      layout,
      [
        ['id', id],
        [COMMAND, command.command],
        [COMMAND_VALUE, value],
      ],
      [face, text],
    ),
    id,
    what: `button #${id} for ${command.command}`,
    width,
    height: BUTTON.height,
  };
}

export function shapeElement(shape: Shape, box: Box, layout: Layout, from: Point | null = null, to: Point | null = null): Made {
  const font: [string, string | number | null][] = layout.font
    ? [
        ['font-family', 'sans-serif'],
        ['font-size', FONT_SIZE],
      ]
    : [];
  const stroke: [string, string | number][] = [
    ['stroke', INK],
    ['stroke-width', 2],
  ];
  switch (shape) {
    case 'text':
      return { fragment: `<text${attributes([['x', box.x], ['y', box.y], ...font])}>Text</text>`, id: null, what: 'text', width: 0, height: 0 };
    case 'rect':
      return { fragment: `<rect${attributes([['x', box.x], ['y', box.y], ['width', box.width], ['height', box.height], ['fill', 'none'], ...stroke])}/>`, id: null, what: 'rectangle', width: 0, height: 0 };
    case 'ellipse': {
      const rx = Math.max(1, Math.floor(box.width / 2));
      const ry = Math.max(1, Math.floor(box.height / 2));
      return {
        fragment: `<ellipse${attributes([['cx', box.x + rx], ['cy', box.y + ry], ['rx', rx], ['ry', ry], ['fill', 'none'], ...stroke])}/>`,
        id: null,
        what: 'ellipse',
        width: 0,
        height: 0,
      };
    }
    case 'line': {
      const a = from ?? { x: box.x, y: box.y };
      const b = to ?? { x: box.x + box.width, y: box.y + box.height };
      return { fragment: `<line${attributes([['x1', a.x], ['y1', a.y], ['x2', b.x], ['y2', b.y], ...stroke])}/>`, id: null, what: 'line', width: 0, height: 0 };
    }
  }
}

export function onTop(doc: Doc): number {
  return doc.root.children.length;
}

