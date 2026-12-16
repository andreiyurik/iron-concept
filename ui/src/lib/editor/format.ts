import { formatPrintf } from '../mimic';
import type { TagInfo } from '../types';

export type Decimals = number | 'whole';

export interface FormatParts {
  prefix: string;
  decimals: Decimals;
  suffix: string;
}

export const DECIMALS: Decimals[] = ['whole', 0, 1, 2, 3, 4];

const CONVERSION = /%(?:%|[-+ 0]*\d*(?:\.\d+)?[dfs])/g;
const SIMPLE = /^%(?:\.(\d))?([df])$/;

function escaped(text: string): string {
  return text.replace(/%/g, '%%');
}

function literal(text: string): string | null {
  return /%(?!%)/.test(text.replace(/%%/g, '')) ? null : text.replace(/%%/g, '%');
}

export function conversions(text: string): string[] {
  return [...text.matchAll(CONVERSION)].map((m) => m[0]).filter((m) => m !== '%%');
}

export function formatProblem(text: string): string | null {
  const stray = text.replace(CONVERSION, '');
  if (stray.includes('%')) return 'a % starts a conversion: write %% for a percent sign';
  const found = conversions(text);
  if (found.length !== 1) return found.length === 0 ? 'it needs one conversion, %d, %f, or %s' : 'it has more than one conversion';
  return null;
}

export function parseFormat(text: string): FormatParts | null {
  if (formatProblem(text)) return null;
  const all = [...text.matchAll(CONVERSION)].filter((m) => m[0] !== '%%');
  const at = all[0];
  const simple = SIMPLE.exec(at[0]);
  if (!simple) return null;
  if (simple[2] === 'f' && simple[1] === undefined) return null;
  const prefix = literal(text.slice(0, at.index));
  const suffix = literal(text.slice(at.index + at[0].length));
  if (prefix === null || suffix === null) return null;
  return { prefix, decimals: simple[2] === 'd' ? 'whole' : Number(simple[1]), suffix };
}

export function buildFormat(parts: FormatParts): string {
  const conversion = parts.decimals === 'whole' ? '%d' : `%.${parts.decimals}f`;
  return `${escaped(parts.prefix)}${conversion}${escaped(parts.suffix)}`;
}

export function unitSuffix(unit: string | null): string {
  return unit ? ` ${unit}` : '';
}

const WHOLE_TYPES = new Set(['int16', 'int32', 'uint16', 'uint32']);

export function defaultFormat(tag: TagInfo): string {
  if (tag.type === 'bool') return '%s';
  return buildFormat({ prefix: '', decimals: WHOLE_TYPES.has(tag.type) ? 'whole' : 1, suffix: unitSuffix(tag.unit) });
}

export function preview(text: string, value: number | boolean | null | undefined): string | null {
  if (value === null || value === undefined || formatProblem(text)) return null;
  return formatPrintf(text, value);
}

export function widest(text: string, tag: TagInfo): string {
  const [low, high] = tag.range ?? [0, 100];
  const sample = [low, high].map((v) => formatPrintf(text, v));
  return sample.reduce((a, b) => (b.length > a.length ? b : a));
}
