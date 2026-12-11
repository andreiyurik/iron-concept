import type { TagState } from './types';

const PREFIX = 'data-iron-';
const ANIMATIONS = ['spin', 'pulse', 'flow'];

export type Direction = 'vertical' | 'horizontal';
export type Stop = { at: number; rgb: [number, number, number] };

export interface Fill {
  direction: Direction;
  min: number;
  max: number;
  origin: number;
  extent: number;
}

export interface Bound {
  element: SVGElement;
  tag: string | null;
  quality: string | null;
  format: string | null;
  classes: { true: string[]; false: string[] };
  animation: { true: string | null; false: string | null };
  visible: { true: boolean; false: boolean };
  fill: Fill | null;
  colors: Stop[] | null;
  command: { name: string; value: number | boolean } | null;
  original: { fill: string | null; attributes: Record<string, string> };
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

function bind(element: SVGElement): Bound {
  const command = attribute(element, 'command');
  const value = attribute(element, 'command-value');
  const colors = attribute(element, 'color-map');
  const animation = (name: string) => attribute(element, name);
  return {
    element,
    tag: attribute(element, 'tag'),
    quality: attribute(element, 'quality'),
    format: attribute(element, 'format'),
    classes: { true: tokens(attribute(element, 'class-true')), false: tokens(attribute(element, 'class-false')) },
    animation: { true: animation('animate-true'), false: animation('animate-false') },
    visible: { true: attribute(element, 'visible-true') !== null, false: attribute(element, 'visible-false') !== null },
    fill: fillOf(element),
    colors: colors ? parseStops(colors) : null,
    command: command !== null && value !== null ? { name: command, value: parseCommandValue(value) } : null,
    original: {
      fill: element.style.getPropertyValue('fill') || null,
      attributes: Object.fromEntries(['x', 'y', 'width', 'height'].map((a) => [a, element.getAttribute(a) ?? ''])),
    },
  };
}

export function collect(root: Element): Bound[] {
  return [...root.querySelectorAll<SVGElement>('*')].filter((e) => [...e.attributes].some((a) => a.name.startsWith(PREFIX))).map(bind);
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

function neutral(bound: Bound): void {
  const { element, original } = bound;
  element.classList.remove(...bound.classes.true, ...bound.classes.false, ...ANIMATIONS.map((n) => `iron-animate-${n}`));
  element.style.removeProperty('display');
  if (original.fill) element.style.setProperty('fill', original.fill);
  else element.style.removeProperty('fill');
  if (bound.fill) for (const [name, value] of Object.entries(original.attributes)) element.setAttribute(name, value);
}

function toggle(bound: Bound, flag: boolean): void {
  const [on, off] = flag ? (['true', 'false'] as const) : (['false', 'true'] as const);
  const { element } = bound;
  element.classList.remove(...bound.classes[off]);
  element.classList.add(...bound.classes[on]);
  if (bound.animation[off]) element.classList.remove(`iron-animate-${bound.animation[off]}`);
  if (bound.animation[on]) element.classList.add(`iron-animate-${bound.animation[on]}`);
  if (bound.visible.true || bound.visible.false) element.style.display = bound.visible[on] ? '' : 'none';
}

function fillTo(bound: Bound, fill: Fill, value: number): void {
  const share = Math.min(1, Math.max(0, (value - fill.min) / (fill.max - fill.min)));
  const size = fill.extent * share;
  if (fill.direction === 'vertical') {
    bound.element.setAttribute('height', String(size));
    bound.element.setAttribute('y', String(fill.origin + fill.extent - size));
  } else {
    bound.element.setAttribute('width', String(size));
  }
}

function showValue(bound: Bound, value: number | boolean): void {
  if (typeof value === 'boolean') {
    toggle(bound, value);
    return;
  }
  if (bound.fill) fillTo(bound, bound.fill, value);
  if (bound.colors) bound.element.style.setProperty('fill', colorAt(bound.colors, value));
}

function isText(element: Element): boolean {
  return ['text', 'tspan'].includes(element.tagName.toLowerCase());
}

function qualityWord(state: TagState | null): string {
  return state === null ? 'NO VALUE' : state.quality;
}

function showText(bound: Bound, state: TagState | null): void {
  if (!isText(bound.element)) return;
  if (!usable(state)) {
    bound.element.textContent = qualityWord(state);
    return;
  }
  const body = formatPrintf(bound.format ?? '%s', state.value);
  bound.element.textContent = state.quality === 'GOOD' ? body : `${body} ${state.quality}`;
}

export function apply(bound: Bound, state: TagState | null): void {
  bound.element.setAttribute('data-quality', qualityOf(state));
  if (bound.tag === null) {
    if (isText(bound.element)) bound.element.textContent = state?.quality === 'GOOD' ? '' : qualityWord(state);
    return;
  }
  showText(bound, state);
  if (usable(state)) showValue(bound, state.value);
  else neutral(bound);
}
