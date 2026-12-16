import type { Node } from './model';
import { referencePattern } from './numbers';

export interface Span {
  start: number;
  end: number;
}

export interface SourceAttribute {
  name: string;
  start: number;
  value: Span;
  quote: string;
}

export interface SourceElement {
  name: string;
  span: Span;
  open: Span;
  attributes: SourceAttribute[];
  children: SourceElement[];
}

const NAME = /[^\s/>=]+/y;
const SPACE = /\s*/y;
const BARE = /[^\s>]*/y;

function skip(text: string, at: number, close: string): number {
  const end = text.indexOf(close, at);
  return end < 0 ? text.length : end + close.length;
}

function doctype(text: string, at: number): number {
  const bracket = text.indexOf('[', at);
  const close = text.indexOf('>', at);
  if (bracket < 0 || (close >= 0 && close < bracket)) return close < 0 ? text.length : close + 1;
  return skip(text, skip(text, bracket, ']'), '>');
}

function match(pattern: RegExp, text: string, at: number): string {
  pattern.lastIndex = at;
  return pattern.exec(text)?.[0] ?? '';
}

function openTag(text: string, start: number): { element: SourceElement; closed: boolean } {
  let at = start + 1;
  const name = match(NAME, text, at);
  at += name.length;
  const attributes: SourceAttribute[] = [];
  for (;;) {
    at += match(SPACE, text, at).length;
    if (text.startsWith('/>', at)) return { element: { name, span: { start, end: at + 2 }, open: { start, end: at + 2 }, attributes, children: [] }, closed: true };
    if (text[at] === '>' || at >= text.length) return { element: { name, span: { start, end: at + 1 }, open: { start, end: at + 1 }, attributes, children: [] }, closed: false };
    const from = at;
    const attribute = match(NAME, text, at);
    at += attribute.length;
    at += match(SPACE, text, at).length;
    if (text[at] !== '=') {
      if (attribute === '') at++;
      continue;
    }
    at += 1 + match(SPACE, text, at + 1).length;
    const quote = text[at];
    if (quote !== '"' && quote !== "'") {
      const bare = match(BARE, text, at);
      attributes.push({ name: attribute, start: from, value: { start: at, end: at + bare.length }, quote: '' });
      at += Math.max(1, bare.length);
      continue;
    }
    const close = text.indexOf(quote, at + 1);
    const end = close < 0 ? text.length : close;
    attributes.push({ name: attribute, start: from, value: { start: at + 1, end }, quote });
    at = end + 1;
  }
}

export function sourceTree(text: string): SourceElement | null {
  const stack: SourceElement[] = [];
  let root: SourceElement | null = null;
  let at = 0;
  while (at < text.length) {
    const lt = text.indexOf('<', at);
    if (lt < 0) break;
    if (text.startsWith('<!--', lt)) at = skip(text, lt, '-->');
    else if (text.startsWith('<![CDATA[', lt)) at = skip(text, lt, ']]>');
    else if (text.startsWith('<!DOCTYPE', lt)) at = doctype(text, lt);
    else if (text.startsWith('<?', lt) || text.startsWith('<!', lt)) at = skip(text, lt, '>');
    else if (text[lt + 1] === '/') {
      at = skip(text, lt, '>');
      const done = stack.pop();
      if (done) done.span.end = at;
    } else {
      const { element, closed } = openTag(text, lt);
      stack.at(-1)?.children.push(element);
      root ??= element;
      if (!closed) stack.push(element);
      at = element.open.end;
    }
    at = Math.max(at, lt + 1);
  }
  return root;
}

export function nodesOf(text: string): Node | null {
  const source = sourceTree(text);
  const read = (at: SourceElement, path: number[]): Node => ({
    name: at.name,
    attributes: Object.fromEntries(at.attributes.map((a) => [a.name, text.slice(a.value.start, a.value.end)])),
    children: at.children.map((c, i) => read(c, [...path, i])),
    path,
    text: '',
  });
  return source ? read(source, []) : null;
}

export function sourceAt(root: SourceElement, path: number[]): SourceElement | undefined {
  let at: SourceElement | undefined = root;
  for (const i of path) at = at?.children[i];
  return at;
}

export function newline(text: string): string {
  return text.includes('\r\n') ? '\r\n' : '\n';
}

export function indentOf(text: string, at: number): string | null {
  const lineStart = text.lastIndexOf('\n', at - 1) + 1;
  const before = text.slice(lineStart, at);
  return /^[ \t]*$/.test(before) ? before : null;
}

export function indentUnit(text: string, root: SourceElement): string {
  for (const parent of [root, ...root.children]) {
    const outer = parent === root ? '' : indentOf(text, parent.span.start);
    const inner = parent.children[0] ? indentOf(text, parent.children[0].span.start) : null;
    if (outer !== null && inner !== null && inner.startsWith(outer) && inner.length > outer.length) return inner.slice(outer.length);
  }
  return '  ';
}

function safeBreaks(text: string, element: SourceElement): number[] {
  const breaks: number[] = [];
  const within = (from: number, to: number, keep: (i: number) => boolean) => {
    for (let i = text.indexOf('\n', from); i >= 0 && i < to; i = text.indexOf('\n', i + 1)) if (keep(i)) breaks.push(i + 1);
  };
  const walk = (e: SourceElement) => {
    within(e.open.start, e.open.end, (i) => !e.attributes.some((a) => a.value.start <= i && i < a.value.end));
    let from = e.open.end;
    for (const child of e.children) {
      if (/^\s*$/.test(text.slice(from, child.span.start))) within(from, child.span.start, () => true);
      walk(child);
      from = child.span.end;
    }
    const close = text.lastIndexOf('</', e.span.end);
    if (e.children.length > 0 && close >= from && /^\s*$/.test(text.slice(from, close))) within(from, close, () => true);
  };
  walk(element);
  return breaks;
}

function shiftedIndent(lead: string, from: string, to: string): string {
  if (lead.startsWith(from)) return to + lead.slice(from.length);
  if (to.length < from.length) return lead.slice(Math.min(lead.length, from.length - to.length));
  return to.slice(from.length) + lead;
}

export function reindented(text: string, element: SourceElement, from: string, to: string): string {
  const own = text.slice(element.span.start, element.span.end);
  if (from === to) return own;
  const base = element.span.start;
  let out = '';
  let last = base;
  for (const lineStart of safeBreaks(text, element)) {
    out += text.slice(last, lineStart);
    const lead = /^[ \t]*/.exec(text.slice(lineStart, element.span.end))?.[0] ?? '';
    out += shiftedIndent(lead, from, to);
    last = lineStart + lead.length;
  }
  return out + text.slice(last, element.span.end);
}


export function withIds(fragment: string, rename: Map<string, string>): string {
  const root = sourceTree(fragment);
  if (!root || rename.size === 0) return fragment;
  const changes: [Span, string][] = [];
  const walk = (e: SourceElement) => {
    for (const a of e.attributes) {
      const value = fragment.slice(a.value.start, a.value.end);
      const next =
        a.name === 'id' ? (rename.get(value) ?? value) : value.replace(referencePattern(a.name), (whole, lead: string, id: string) => (rename.has(id) ? `${lead}${rename.get(id)}` : whole));
      if (next !== value) changes.push([a.value, next]);
    }
    e.children.forEach(walk);
  };
  walk(root);
  let out = fragment;
  for (const [span, value] of changes.reverse()) out = out.slice(0, span.start) + value + out.slice(span.end);
  return out;
}

export function idsOf(text: string, element: SourceElement): string[] {
  const own = element.attributes.filter((a) => a.name === 'id').map((a) => text.slice(a.value.start, a.value.end));
  return [...own, ...element.children.flatMap((c) => idsOf(text, c))];
}

export function uniqueIds(taken: Set<string>, wanted: string[]): Map<string, string> {
  const rename = new Map<string, string>();
  for (const id of wanted) {
    if (!taken.has(id)) {
      taken.add(id);
      continue;
    }
    const stem = id.replace(/-\d+$/, '');
    let n = 2;
    while (taken.has(`${stem}-${n}`)) n++;
    taken.add(`${stem}-${n}`);
    rename.set(id, `${stem}-${n}`);
  }
  return rename;
}
