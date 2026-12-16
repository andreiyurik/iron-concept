import { isAttributeEdit, type Address, type AttributeEdit, type Edit, type TextEdit } from './model';
import { sourceAt, sourceTree, type SourceElement } from './source';

export interface Exact {
  skip: number;
  before: string;
  after: string;
}

interface Located {
  path: number[];
  element: SourceElement;
  parent: SourceElement | null;
}

function find(element: SourceElement, text: string, id: string, path: number[]): Located | null {
  for (const [i, child] of element.children.entries()) {
    const own = child.attributes.find((a) => a.name === 'id');
    if (own && text.slice(own.value.start, own.value.end) === id) return { path: [...path, i], element: child, parent: element };
    const deeper = find(child, text, id, [...path, i]);
    if (deeper) return deeper;
  }
  return null;
}

export function locate(text: string, address: Address): Located | null {
  const root = sourceTree(text);
  if (!root) return null;
  if (typeof address === 'string') return find(root, text, address, []);
  const element = sourceAt(root, address);
  const parent = address.length > 0 ? (sourceAt(root, address.slice(0, -1)) ?? null) : null;
  return element ? { path: address, element, parent } : null;
}

const splice = (text: string, start: number, end: number, put: string) => text.slice(0, start) + put + text.slice(end);

function escaped(value: string, quote: string): string {
  return value.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(new RegExp(quote, 'g'), quote === '"' ? '&quot;' : '&apos;');
}

const ENTITIES: Record<string, string> = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'" };

export function decoded(raw: string): string {
  return raw.replace(/&(#x[0-9a-fA-F]+|#\d+|amp|lt|gt|quot|apos);/g, (_, name: string) =>
    name.startsWith('#x') ? String.fromCodePoint(parseInt(name.slice(2), 16)) : name.startsWith('#') ? String.fromCodePoint(Number(name.slice(1))) : ENTITIES[name],
  );
}

export function ownLine(text: string, start: number, end: number): [number, number] {
  const lineStart = text.lastIndexOf('\n', start - 1) + 1;
  const newline = text.indexOf('\n', end);
  if (newline < 0) return [start, end];
  const blank = (s: string) => /^[ \t\r\n]*$/.test(s);
  return blank(text.slice(lineStart, start)) && blank(text.slice(end, newline + 1)) ? [lineStart, newline + 1] : [start, end];
}

function indentation(text: string, at: number): [string, string] | null {
  const newline = text.lastIndexOf('\n', at - 1);
  if (newline < 0) return null;
  const indent = text.slice(newline + 1, at);
  if (!/^[ \t]*$/.test(indent)) return null;
  return [text.slice(0, newline + 1).endsWith('\r\n') ? '\r\n' : '\n', indent];
}

function selfClosing(text: string, e: SourceElement): boolean {
  return e.open.end === e.span.end && text.slice(e.open.end - 2, e.open.end) === '/>';
}

function contentOf(text: string, e: SourceElement): [number, number] | null {
  return selfClosing(text, e) ? null : [e.open.end, text.lastIndexOf('</', e.span.end)];
}

function gapOf(text: string, parent: SourceElement, index: number): [number, number] | null {
  const content = contentOf(text, parent);
  if (!content) return null;
  return [index === 0 ? content[0] : parent.children[index - 1].span.end, parent.children[index]?.span.start ?? content[1]];
}

function codePoints(text: string, count: number): number | null {
  let at = 0;
  for (let n = 0; n < count; n++) {
    if (at >= text.length) return null;
    at += (text.codePointAt(at) ?? 0) > 0xffff ? 2 : 1;
  }
  return at;
}

function add(text: string, parent: SourceElement, index: number, fragment: string, exact?: Exact): string | null {
  if (index > parent.children.length) return null;
  if (exact) {
    const gap = gapOf(text, parent, index);
    const at = gap ? codePoints(text.slice(gap[0], gap[1]), exact.skip) : null;
    return gap && at !== null ? splice(text, gap[0] + at, gap[0] + at, exact.before + fragment + exact.after) : null;
  }
  const next = parent.children[index];
  const previous = parent.children.at(-1);
  if (next) {
    const shape = indentation(text, next.span.start);
    return splice(text, next.span.start, next.span.start, shape ? `${fragment}${shape[0]}${shape[1]}` : fragment);
  }
  if (previous) {
    const shape = indentation(text, previous.span.start);
    return splice(text, previous.span.end, previous.span.end, shape ? `${shape[0]}${shape[1]}${fragment}` : fragment);
  }
  const content = contentOf(text, parent);
  if (content) return splice(text, content[1], content[1], fragment);
  return splice(text, parent.open.end - 2, parent.open.end, `>${fragment}</${parent.name}>`);
}

function attribute(text: string, element: SourceElement, edit: AttributeEdit): string | null {
  const own = element.attributes.find((a) => a.name === edit.attribute);
  if (edit.op === 'remove') {
    if (!own) return null;
    const start = text.slice(0, own.start).trimEnd().length;
    return splice(text, start, own.value.end + own.quote.length, '');
  }
  if (own) return splice(text, own.value.start, own.value.end, escaped(edit.value, own.quote || '"'));
  const last = element.attributes.at(-1);
  const at = last ? last.value.end + last.quote.length : element.open.start + 1 + element.name.length;
  return splice(text, at, at, ` ${edit.attribute}="${escaped(edit.value, '"')}"`);
}

function textOnly(text: string, e: SourceElement): [number, number] | null {
  const content = contentOf(text, e);
  if (e.children.length > 0) return null;
  return content ?? [e.open.end - 2, e.open.end];
}

function contentText(text: string, element: SourceElement, edit: TextEdit): string | null {
  const span = textOnly(text, element);
  if (!span) return null;
  const put = edit.text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  if (selfClosing(text, element)) return splice(text, span[0], span[1], `>${put}</${element.name}>`);
  return splice(text, span[0], span[1], put);
}

export function applied(text: string, edit: Edit): string | null {
  if (edit.op === 'add') {
    const parent = locate(text, edit.parent);
    return parent ? add(text, parent.element, edit.index, edit.fragment, edit.exact) : null;
  }
  const found = locate(text, edit.element);
  if (!found) return null;
  if (isAttributeEdit(edit)) return attribute(text, found.element, edit);
  if ('text' in edit) return contentText(text, found.element, edit);
  if (found.path.length === 0) return null;
  const [start, end] = ownLine(text, found.element.span.start, found.element.span.end);
  return splice(text, start, end, '');
}

function inverseOf(text: string, edit: Edit): Edit | null {
  if (edit.op === 'add') {
    const parent = locate(text, edit.parent);
    return parent ? { op: 'remove', element: [...parent.path, edit.index] } : null;
  }
  const found = locate(text, edit.element);
  if (!found) return null;
  if ('text' in edit) {
    const span = textOnly(text, found.element);
    return span ? { op: 'set', element: found.path, text: selfClosing(text, found.element) ? '' : decoded(text.slice(span[0], span[1])) } : null;
  }
  if (isAttributeEdit(edit)) {
    const own = found.element.attributes.find((a) => a.name === edit.attribute);
    if (!own) return edit.op === 'set' ? { op: 'remove', element: found.path, attribute: edit.attribute } : null;
    return { op: 'set', element: found.path, attribute: edit.attribute, value: decoded(text.slice(own.value.start, own.value.end)) };
  }
  const parent = found.parent;
  if (!parent) return null;
  const index = found.path[found.path.length - 1];
  const { span } = found.element;
  const [start, end] = ownLine(text, span.start, span.end);
  const from = index === 0 ? parent.open.end : parent.children[index - 1].span.end;
  const exact = { skip: [...text.slice(from, start)].length, before: text.slice(start, span.start), after: text.slice(span.end, end) };
  return { op: 'add', parent: found.path.slice(0, -1), index, fragment: text.slice(span.start, span.end), exact };
}

export function undoOf(text: string, edits: Edit[]): { undo: Edit[]; after: string } | null {
  let now = text;
  const undo: Edit[] = [];
  for (const edit of edits) {
    const back = inverseOf(now, edit);
    const next = applied(now, edit);
    if (!back || next === null) return null;
    undo.unshift(back);
    now = next;
  }
  return { undo, after: now };
}

function spanning(before: SourceElement, after: SourceElement, from: number, toBefore: number, toAfter: number): number[] {
  const path: number[] = [];
  let b = before;
  let a = after;
  for (;;) {
    const i = a.children.findIndex((c, k) => c.span.start <= from && toAfter <= c.span.end && b.children[k] && b.children[k].span.start <= from && toBefore <= b.children[k].span.end);
    if (i < 0) return path;
    path.push(i);
    a = a.children[i];
    b = b.children[i];
  }
}

export function undoBetween(before: string, after: string): Edit[] | null {
  if (before === after) return [];
  let p = 0;
  while (p < before.length && p < after.length && before[p] === after[p]) p++;
  let q = 0;
  while (q < before.length - p && q < after.length - p && before[before.length - 1 - q] === after[after.length - 1 - q]) q++;
  const a = sourceTree(after);
  const b = sourceTree(before);
  if (!a || !b) return null;
  const path = spanning(b, a, p, before.length - q, after.length - q);
  if (path.length === 0) return null;
  const restore = inverseOf(before, { op: 'remove', element: path });
  if (!restore) return null;
  const undo: Edit[] = [{ op: 'remove', element: path }, restore];
  return replayed(after, undo) === before ? undo : null;
}

export function replayed(text: string, edits: Edit[]): string | null {
  let now: string | null = text;
  for (const edit of edits) now = now === null ? null : applied(now, edit);
  return now;
}
