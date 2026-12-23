import { formatReading, invented } from './display';
import type { TagInfo, TagState } from './types';

const PREFIX = 'data-iron-';
const TEXT_NODE = 3;

export type Direction = 'vertical' | 'horizontal';
export type Stop = { at: number; rgb: [number, number, number] };

export interface Fill {
  direction: Direction;
  min: number;
  max: number;
  origin: number;
  extent: number;
}

export interface Binding {
  tag: string | null;
  quality: string | null;
  besideValue: boolean;
  text: boolean;
  format: string | null;
  classes: { true: string[]; false: string[] };
  animation: { true: string | null; false: string | null };
  visible: { true: boolean; false: boolean };
  fill: Fill | null;
  colors: Stop[] | null;
  command: { name: string; value: number | boolean } | null;
  original: { fill: string | null; geometry: Record<string, string> };
}

export interface Look {
  quality: string;
  text: string | null;
  classes: Record<string, boolean>;
  display: string | null;
  fill: string | null;
  geometry: Record<string, string> | null;
}

export interface Surface {
  textContent: string | null;
  readonly firstChild: { nodeType: number; nodeValue: string | null } | null;
  readonly lastChild: unknown;
  setAttribute(name: string, value: string): void;
  classList: { toggle(name: string, on: boolean): boolean };
  style: { display: string; setProperty(name: string, value: string): void; removeProperty(name: string): string };
}

export interface Bound {
  element: SVGElement;
  binding: Binding;
  shown: Look | null;
}

function attribute(element: Element, name: string): string | null {
  return element.getAttribute(PREFIX + name);
}

function tokens(text: string | null): string[] {
  return (text ?? '').split(/\s+/).filter(Boolean);
}

function parseRange(text: string): [number, number] {
  const [min, max] = text.replace(/[[\]]/g, '').split(',').map(Number);
  return [min, max];
}

function parseStops(text: string): Stop[] {
  return tokens(text).map((stop) => {
    const [at, color] = stop.split(':');
    const hex = parseInt(color.slice(1), 16);
    return { at: Number(at), rgb: [(hex >> 16) & 255, (hex >> 8) & 255, hex & 255] };
  });
}

function parseCommandValue(text: string): number | boolean {
  return text === 'true' ? true : text === 'false' ? false : Number(text);
}

function fillOf(element: Element): Fill | null {
  const direction = attribute(element, 'fill') as Direction | null;
  const range = attribute(element, 'range');
  if (!direction || !range) return null;
  const [min, max] = parseRange(range);
  const [origin, extent] = direction === 'vertical' ? ['y', 'height'] : ['x', 'width'];
  return { direction, min, max, origin: Number(element.getAttribute(origin)), extent: Number(element.getAttribute(extent)) };
}

export function geometryOf(element: Pick<Element, 'getAttribute'>): Record<string, string> {
  return Object.fromEntries(
    ['x', 'y', 'width', 'height'].flatMap((name) => {
      const value = element.getAttribute(name);
      return value === null ? [] : [[name, value]];
    }),
  );
}

function isText(element: Element): boolean {
  return ['text', 'tspan'].includes(element.tagName.toLowerCase());
}

function bind(element: SVGElement): Bound {
  const command = attribute(element, 'command');
  const value = attribute(element, 'command-value');
  const colors = attribute(element, 'color-map');
  const fill = fillOf(element);
  const binding: Binding = {
    tag: attribute(element, 'tag'),
    quality: attribute(element, 'quality'),
    besideValue: false,
    text: isText(element),
    format: attribute(element, 'format'),
    classes: { true: tokens(attribute(element, 'class-true')), false: tokens(attribute(element, 'class-false')) },
    animation: { true: attribute(element, 'animate-true'), false: attribute(element, 'animate-false') },
    visible: { true: attribute(element, 'visible-true') !== null, false: attribute(element, 'visible-false') !== null },
    fill,
    colors: colors ? parseStops(colors) : null,
    command: command !== null && value !== null ? { name: command, value: parseCommandValue(value) } : null,
    original: {
      fill: element.style.getPropertyValue('fill') || null,
      geometry: fill ? geometryOf(element) : {},
    },
  };
  return { element, binding, shown: null };
}

export function collect(root: Element): Bound[] {
  const bounds = [...root.querySelectorAll<SVGElement>('*')].filter((e) => [...e.attributes].some((a) => a.name.startsWith(PREFIX))).map(bind);
  const shown = ({ text, visible }: Binding) => text && !visible.true && !visible.false;
  const written = new Set(bounds.filter((b) => shown(b.binding)).map((b) => b.binding.tag));
  for (const { binding } of bounds) binding.besideValue = binding.tag === null && binding.quality !== null && written.has(binding.quality);
  return bounds;
}

export function byTag(bounds: Bound[]): Map<string, Bound[]> {
  const index = new Map<string, Bound[]>();
  for (const bound of bounds) {
    const path = bound.binding.tag ?? bound.binding.quality;
    if (path !== null) index.set(path, [...(index.get(path) ?? []), bound]);
  }
  return index;
}

export function qualityOf(state: TagState | null): string {
  return state ? state.quality : 'UNKNOWN';
}

export function usable(state: TagState | null): state is TagState & { value: number | boolean } {
  return state !== null && state.quality !== 'BAD' && state.value !== null;
}

export function formatPrintf(format: string, value: number | boolean): string {
  const text = String(value);
  return format.replace(/%(%|([-+ 0]*)(\d+)?(?:\.(\d+))?([dfs]))/g, (_, all, flags = '', width, precision, conversion) => {
    if (all === '%') return '%';
    const number = typeof value === 'boolean' ? Number(value) : value;
    const body = conversion === 'd' ? String(Math.round(number)) : conversion === 'f' ? number.toFixed(Number(precision ?? 6)) : text;
    const signed = flags.includes('+') && conversion !== 's' && number >= 0 ? `+${body}` : body;
    const size = Number(width ?? 0);
    if (flags.includes('-')) return signed.padEnd(size);
    return signed.padStart(size, flags.includes('0') && conversion !== 's' ? '0' : ' ');
  });
}

export function colorAt(stops: Stop[], value: number): string {
  const last = stops.length - 1;
  if (value <= stops[0].at) return rgb(stops[0].rgb);
  if (value >= stops[last].at) return rgb(stops[last].rgb);
  const upper = stops.findIndex((s) => s.at >= value);
  const [from, to] = [stops[upper - 1], stops[upper]];
  const share = (value - from.at) / (to.at - from.at);
  return rgb(from.rgb.map((c, i) => c + (to.rgb[i] - c) * share) as [number, number, number]);
}

function rgb(channels: [number, number, number]): string {
  return `rgb(${channels.map(Math.round).join(', ')})`;
}

function qualityWord(state: TagState | null, tag: TagInfo | undefined): string {
  if (state === null) return 'NO VALUE';
  return invented(state, tag) ? 'SIMULATED' : state.quality;
}

function animationClass(name: string | null): string[] {
  return name ? [`iron-animate-${name}`] : [];
}

function classesFor(binding: Binding, flag: boolean | null): Record<string, boolean> {
  const sides = (on: boolean) => [...binding.classes[`${on}`], ...animationClass(binding.animation[`${on}`])];
  const classes: Record<string, boolean> = {};
  for (const name of [...sides(true), ...sides(false)]) classes[name] = false;
  if (flag !== null) for (const name of sides(flag)) classes[name] = true;
  return classes;
}

function geometryAt(fill: Fill, value: number, original: Record<string, string>): Record<string, string> {
  const share = Math.min(1, Math.max(0, (value - fill.min) / (fill.max - fill.min)));
  const size = fill.extent * share;
  if (fill.direction === 'horizontal') return { ...original, width: String(size) };
  return { ...original, height: String(size), y: String(fill.origin + fill.extent - size) };
}

function textFor(binding: Binding, state: TagState | null, tag: TagInfo | undefined): string | null {
  if (!binding.text) return null;
  if (binding.tag === null) return state?.quality === 'GOOD' || binding.besideValue ? '' : qualityWord(state, tag);
  if (!usable(state)) return qualityWord(state, tag);
  const plain = typeof state.value === 'number' && binding.format === null;
  const body = plain ? formatReading(state.value as number, tag) : formatPrintf(binding.format ?? '%s', state.value);
  return state.quality === 'GOOD' ? body : `${body} ${qualityWord(state, tag)}`;
}

export function look(binding: Binding, state: TagState | null, tag?: TagInfo): Look {
  const value = binding.tag !== null && usable(state) ? state.value : null;
  const flag = typeof value === 'boolean' ? value : null;
  const number = typeof value === 'number' ? value : null;
  const showing = binding.visible.true || binding.visible.false;
  return {
    quality: qualityOf(state),
    text: textFor(binding, state, tag),
    classes: binding.tag === null ? {} : classesFor(binding, flag),
    display: showing ? (flag === null || binding.visible[`${flag}`] ? '' : 'none') : null,
    fill: binding.colors ? (number === null ? (binding.original.fill ?? '') : colorAt(binding.colors, number)) : null,
    geometry: binding.fill ? (number === null ? binding.original.geometry : geometryAt(binding.fill, number, binding.original.geometry)) : null,
  };
}

function writeText(target: Surface, text: string): void {
  const only = target.firstChild;
  if (only && only === target.lastChild && only.nodeType === TEXT_NODE) only.nodeValue = text;
  else target.textContent = text;
}

export function paint(target: Surface, last: Look | null, next: Look): void {
  if (last?.quality !== next.quality) target.setAttribute('data-quality', next.quality);
  if (next.text !== null && last?.text !== next.text) writeText(target, next.text);
  for (const [name, on] of Object.entries(next.classes)) if (last?.classes[name] !== on) target.classList.toggle(name, on);
  if (next.display !== null && last?.display !== next.display) target.style.display = next.display;
  if (next.fill !== null && last?.fill !== next.fill) {
    if (next.fill) target.style.setProperty('fill', next.fill);
    else target.style.removeProperty('fill');
  }
  for (const [name, value] of Object.entries(next.geometry ?? {})) if (last?.geometry?.[name] !== value) target.setAttribute(name, value);
}

export function show(bounds: Bound[], state: TagState | null, tag: TagInfo | undefined): void {
  for (const bound of bounds) {
    const next = look(bound.binding, state, tag);
    paint(bound.element, bound.shown, next);
    bound.shown = next;
  }
}
