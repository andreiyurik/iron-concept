import type { Direction, Port, Slot, SymbolSpec } from './manifest';

export type QuarterTurn = 0 | 90 | 180 | 270;

export interface SlotBinding {
  tag: string;
  attributes?: Readonly<Record<string, string>>;
}

export interface Placement {
  id: string;
  x: number;
  y: number;
  width?: number;
  height?: number;
  rotate?: QuarterTurn;
  bind?: Readonly<Record<string, SlotBinding>>;
  texts?: Readonly<Record<string, string>>;
}

export interface Instance {
  fragment: string;
  ids: string[];
  ports: Port[];
}

const ID_PATTERN = /^[A-Za-z_][A-Za-z0-9_.-]*$/;
const TAG = /<(\/?)([A-Za-z]+)((?:\s+[\w:-]+="[^"]*")*)\s*(\/?)>/g;
const COMMAND_VALUE = 'data-iron-command-value';
const TURNS: readonly Direction[] = ['north', 'east', 'south', 'west'];

interface Tag {
  start: number;
  end: number;
  closing: boolean;
  name: string;
  attributes: string;
  empty: boolean;
}

function tags(source: string): Tag[] {
  return [...source.matchAll(TAG)].map((m) => ({
    start: m.index,
    end: m.index + m[0].length,
    closing: m[1] === '/',
    name: m[2],
    attributes: m[3],
    empty: m[4] === '/',
  }));
}

function escapeAttribute(value: string): string {
  return value.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/"/g, '&quot;');
}

function escapeText(value: string): string {
  return value.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
}

function rounded(n: number): number {
  return Math.round(n * 1000) / 1000 + 0;
}

function number(n: number): string {
  return String(rounded(n));
}

export function idsOf(source: string): string[] {
  return [...source.matchAll(/\sid="([^"]*)"/g)].map((m) => m[1]);
}

function openingTag(source: string, id: string): Tag {
  const found = tags(source).find((t) => !t.closing && t.attributes.includes(` id="${id}"`));
  if (!found) throw new Error(`the symbol has no element with id '${id}'`);
  return found;
}

function elementEnd(source: string, open: Tag): number {
  if (open.empty) return open.end;
  let depth = 0;
  for (const t of tags(source.slice(open.start))) {
    if (t.name !== open.name || t.empty) continue;
    depth += t.closing ? -1 : 1;
    if (depth === 0) return open.start + t.end;
  }
  throw new Error(`<${open.name}> is never closed`);
}

function removeElement(source: string, id: string): string {
  const open = openingTag(source, id);
  const end = elementEnd(source, open);
  const lineStart = source.lastIndexOf('\n', open.start - 1);
  const from = /^\s*$/.test(source.slice(lineStart + 1, open.start)) ? lineStart : open.start;
  return source.slice(0, from) + source.slice(end);
}

function addAttributes(source: string, id: string, attributes: Record<string, string>): string {
  const open = openingTag(source, id);
  let head = source.slice(open.start, open.end);
  for (const [name, value] of Object.entries(attributes)) {
    const existing = new RegExp(`\\s${name}="([^"]*)"`).exec(head);
    if (existing && name === 'class') {
      head = head.replace(existing[0], ` class="${escapeAttribute(`${existing[1]} ${value}`.trim())}"`);
    } else if (existing) {
      throw new Error(`the part '${id}' already has ${name}`);
    } else {
      head = head.replace(/\s*(\/?)>$/, ` ${name}="${escapeAttribute(value)}"$1>`);
    }
  }
  return source.slice(0, open.start) + head + source.slice(open.end);
}

function replaceText(source: string, id: string, text: string): string {
  const open = openingTag(source, id);
  if (open.name !== 'text' || open.empty) throw new Error(`the part '${id}' is not a text`);
  const close = source.indexOf('</text>', open.end);
  return source.slice(0, open.end) + escapeText(text) + source.slice(close);
}

function slotAttributes(spec: SymbolSpec, slot: Slot, binding: SlotBinding): Map<string, Record<string, string>> {
  const declared = new Set(slot.parts.flatMap((p) => Object.keys(p.attributes)));
  for (const name of Object.keys(binding.attributes ?? {})) {
    if (!declared.has(name)) throw new Error(`the slot '${slot.name}' of ${spec.id} does not write ${name}`);
  }
  if (slot.kind === 'command' && !binding.attributes?.[COMMAND_VALUE]) {
    throw new Error(`the slot '${slot.name}' of ${spec.id} sends a command: give ${COMMAND_VALUE}, a number or true or false`);
  }
  const reference = slot.kind === 'command' ? 'data-iron-command' : 'data-iron-tag';
  const byPart = new Map<string, Record<string, string>>();
  for (const part of slot.parts) {
    const overridden = Object.fromEntries(Object.entries(part.attributes).map(([name, value]) => [name, binding.attributes?.[name] ?? value]));
    byPart.set(part.part, { [reference]: binding.tag, ...overridden });
  }
  return byPart;
}

interface Frame {
  scaleX: number;
  scaleY: number;
  turn: QuarterTurn;
  dx: number;
  dy: number;
}

function frameOf(spec: SymbolSpec, placement: Placement): Frame {
  const turn = placement.rotate ?? 0;
  const sideways = turn === 90 || turn === 270;
  const width = placement.width ?? (sideways ? spec.size.height : spec.size.width);
  const height = placement.height ?? (sideways ? spec.size.width : spec.size.height);
  if (!(width > 0 && height > 0)) throw new Error('an instance has a positive width and height');
  const scaleX = (sideways ? height : width) / spec.size.width;
  const scaleY = (sideways ? width : height) / spec.size.height;
  const offset: Record<QuarterTurn, [number, number]> = { 0: [0, 0], 90: [width, 0], 180: [width, height], 270: [0, height] };
  const [ox, oy] = offset[turn];
  return { scaleX: rounded(scaleX), scaleY: rounded(scaleY), turn, dx: rounded(placement.x + ox), dy: rounded(placement.y + oy) };
}

function transformOf(frame: Frame): string {
  const parts = [`translate(${number(frame.dx)} ${number(frame.dy)})`];
  if (frame.turn !== 0) parts.push(`rotate(${frame.turn})`);
  if (frame.scaleX !== 1 || frame.scaleY !== 1) {
    parts.push(frame.scaleX === frame.scaleY ? `scale(${number(frame.scaleX)})` : `scale(${number(frame.scaleX)} ${number(frame.scaleY)})`);
  }
  return parts.join(' ');
}

function placePort(port: Port, frame: Frame): Port {
  const u = port.x * frame.scaleX;
  const v = port.y * frame.scaleY;
  const turned: Record<QuarterTurn, [number, number]> = { 0: [u, v], 90: [-v, u], 180: [-u, -v], 270: [v, -u] };
  const [x, y] = turned[frame.turn];
  const direction = TURNS[(TURNS.indexOf(port.direction) + frame.turn / 90) % 4];
  return { name: port.name, x: rounded(x + frame.dx), y: rounded(y + frame.dy), direction };
}

function uprightTexts(source: string, turn: QuarterTurn): string {
  if (turn === 0) return source;
  const counter = (360 - turn) % 360;
  return source.replace(/<text\b([^>]*)>/g, (_head, attributes: string) => {
    const at = (name: string) => Number(new RegExp(`\\s${name}="([^"]*)"`).exec(attributes)?.[1] ?? 0);
    return `<text${attributes} transform="rotate(${counter} ${number(at('x'))} ${number(at('y'))})">`;
  });
}

function renamed(source: string, stem: string, id: string): string {
  return source.replace(new RegExp(`(\\sid="|url\\(#)${stem}(?=["\\)-])`, 'g'), `$1${id}`);
}

export function instanceIds(spec: SymbolSpec, source: string, id: string): string[] {
  return idsOf(renamed(source, spec.id, id));
}

export function freeId(spec: SymbolSpec, source: string, taken: ReadonlySet<string>, base: string = spec.id): string {
  for (let n = 1; ; n++) {
    const candidate = n === 1 ? base : `${base}-${n}`;
    if (instanceIds(spec, source, candidate).every((id) => !taken.has(id))) return candidate;
  }
}

export function instantiate(spec: SymbolSpec, source: string, placement: Placement, taken: ReadonlySet<string>): Instance {
  if (!ID_PATTERN.test(placement.id)) throw new Error(`'${placement.id}' cannot be an id: start with a letter or _, then letters, digits, _, -, or .`);
  const bind = placement.bind ?? {};
  const unknown = Object.keys(bind).find((name) => !spec.slots.some((s) => s.name === name));
  if (unknown) throw new Error(`${spec.id} has no slot '${unknown}'; it has ${spec.slots.map((s) => s.name).join(', ') || 'none'}`);
  let text = source.trim();
  for (const slot of spec.slots) {
    const binding = bind[slot.name];
    if (!binding) {
      if (slot.optional) for (const part of slot.parts) text = removeElement(text, `${spec.id}-${part.part}`);
      continue;
    }
    for (const [part, attributes] of slotAttributes(spec, slot, binding)) text = addAttributes(text, `${spec.id}-${part}`, attributes);
  }
  for (const [part, value] of Object.entries(placement.texts ?? {})) {
    if (!spec.texts.includes(part)) throw new Error(`${spec.id} has no text '${part}'; it has ${spec.texts.join(', ') || 'none'}`);
    text = replaceText(text, `${spec.id}-${part}`, value);
  }
  const frame = frameOf(spec, placement);
  text = uprightTexts(text, frame.turn);
  text = addAttributes(text, spec.id, { transform: transformOf(frame) });
  text = renamed(text, spec.id, placement.id);
  const ids = idsOf(text);
  const clashing = ids.filter((id) => taken.has(id));
  if (clashing.length > 0) throw new Error(`the ids ${clashing.join(', ')} are already in the mimic: use another id, such as ${freeId(spec, source, taken, placement.id)}`);
  return { fragment: text, ids, ports: spec.ports.map((p) => placePort(p, frame)) };
}

export function transformFor(spec: SymbolSpec, placement: Pick<Placement, 'x' | 'y' | 'width' | 'height' | 'rotate'>): string {
  return transformOf(frameOf(spec, { id: '', ...placement }));
}
