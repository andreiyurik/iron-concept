import type { CommandDefinition, TagInfo } from '../types';
import { defaultFormat } from './format';
import { addressOf, describeNode, type AttributeEdit, type Node } from './model';
import { PLAIN_NUMBER } from './numbers';
import { defaultStops, stopsText } from './stops';

export const PREFIX = 'data-iron-';
export const TAG = `${PREFIX}tag`;
export const FORMAT = `${PREFIX}format`;
export const FILL = `${PREFIX}fill`;
export const RANGE = `${PREFIX}range`;
export const COLOR_MAP = `${PREFIX}color-map`;
export const QUALITY = `${PREFIX}quality`;
export const COMMAND = `${PREFIX}command`;
export const COMMAND_VALUE = `${PREFIX}command-value`;

export type When = 'true' | 'false';
export type Switch = 'class' | 'animate' | 'visible';
export type Effect = 'format' | Switch | 'fill' | 'color-map' | 'quality' | 'command';

export const SWITCHES: Switch[] = ['class', 'animate', 'visible'];
export const WHENS: When[] = ['true', 'false'];
export const ANIMATIONS = ['spin', 'pulse', 'flow'] as const;

export function switchAttribute(effect: Switch, when: When): string {
  return `${PREFIX}${effect}-${when}`;
}

export const NEEDS_TAG = [FORMAT, FILL, RANGE, COLOR_MAP, ...SWITCHES.flatMap((s) => WHENS.map((w) => switchAttribute(s, w)))];

export function isBool(tag: TagInfo | undefined): boolean {
  return tag?.type === 'bool';
}

export function isNumeric(tag: TagInfo | undefined): boolean {
  return tag !== undefined && tag.type !== 'bool';
}

const TEXTS = new Set(['text', 'tspan']);

export function isText(node: Node): boolean {
  return TEXTS.has(node.name);
}

export function canFill(node: Node): boolean {
  return node.name === 'rect' && ['x', 'y', 'width', 'height'].every((a) => PLAIN_NUMBER.test((node.attributes[a] ?? '').trim()));
}

export function present(node: Node, effect: Effect): boolean {
  const a = node.attributes;
  switch (effect) {
    case 'format':
      return a[FORMAT] !== undefined;
    case 'fill':
      return a[FILL] !== undefined || a[RANGE] !== undefined;
    case 'color-map':
      return a[COLOR_MAP] !== undefined;
    case 'quality':
      return a[QUALITY] !== undefined;
    case 'command':
      return a[COMMAND] !== undefined || a[COMMAND_VALUE] !== undefined;
    default:
      return WHENS.some((w) => a[switchAttribute(effect, w)] !== undefined);
  }
}

export function offered(node: Node, tag: TagInfo | undefined): Effect[] {
  const bound = node.attributes[TAG] !== undefined;
  const list: Effect[] = [];
  if (bound && isText(node)) list.push('format');
  if (bound && isBool(tag)) list.push(...SWITCHES);
  if (bound && isNumeric(tag) && canFill(node)) list.push('fill');
  if (bound && isNumeric(tag)) list.push('color-map');
  if (!bound && isText(node)) list.push('quality');
  return list;
}

export function offeredToAll(nodes: Node[], tagOf: (node: Node) => TagInfo | undefined): Effect[] {
  if (nodes.length === 0) return [];
  return nodes.map((n) => offered(n, tagOf(n))).reduce((a, b) => a.filter((e) => b.includes(e)));
}

export interface Shared {
  value: string | null;
  mixed: boolean;
}

export function shared(nodes: Node[], attribute: string): Shared {
  const values = nodes.map((n) => n.attributes[attribute] ?? null);
  return { value: values[0] ?? null, mixed: values.some((v) => v !== values[0]) };
}

export type Change = [attribute: string, value: string | null];

export function changeEdits(nodes: Node[], changes: Change[]): AttributeEdit[] {
  return nodes.flatMap((node) => {
    const element = addressOf(node);
    return changes.flatMap(([attribute, value]): AttributeEdit[] => {
      const now = node.attributes[attribute];
      if (value === null) return now === undefined ? [] : [{ op: 'remove', element, attribute }];
      return now === value ? [] : [{ op: 'set', element, attribute, value }];
    });
  });
}

export function unbindChanges(node: Node): Change[] {
  return [TAG, ...NEEDS_TAG].filter((a) => node.attributes[a] !== undefined).map((a): Change => [a, null]);
}

export function removalChanges(effect: Effect): Change[] {
  switch (effect) {
    case 'format':
      return [[FORMAT, null]];
    case 'fill':
      return [
        [FILL, null],
        [RANGE, null],
      ];
    case 'color-map':
      return [[COLOR_MAP, null]];
    case 'quality':
      return [[QUALITY, null]];
    case 'command':
      return [
        [COMMAND, null],
        [COMMAND_VALUE, null],
      ];
    default:
      return WHENS.map((w): Change => [switchAttribute(effect, w), null]);
  }
}

export function rangeText(range: [number, number] | null): string {
  const [low, high] = range ?? [0, 100];
  return `[${low}, ${high}]`;
}

export function parseRange(text: string | null | undefined): [number, number] | null {
  const match = /^\s*\[\s*([^,\]]+)\s*,\s*([^\]]+)\s*\]\s*$/.exec(text ?? '');
  if (!match) return null;
  const [low, high] = [match[1], match[2]].map((v) => (PLAIN_NUMBER.test(v.trim()) ? Number(v) : Number.NaN));
  return Number.isFinite(low) && Number.isFinite(high) ? [low, high] : null;
}

export function additionChanges(effect: Effect, tag: TagInfo | undefined, boundTag: string | null): Change[] {
  switch (effect) {
    case 'format':
      return [[FORMAT, tag ? defaultFormat(tag) : '%s']];
    case 'fill':
      return [
        [FILL, 'vertical'],
        [RANGE, rangeText(tag?.range ?? null)],
      ];
    case 'color-map':
      return [[COLOR_MAP, stopsText(defaultStops(tag?.range ?? null))]];
    case 'quality':
      return boundTag ? [[QUALITY, boundTag]] : [];
    case 'class':
      return [
        [switchAttribute('class', 'true'), 'state-on'],
        [switchAttribute('class', 'false'), 'state-off'],
      ];
    case 'animate':
      return [[switchAttribute('animate', 'true'), 'spin']];
    case 'visible':
      return [[switchAttribute('visible', 'true'), '']];
    case 'command':
      return [];
  }
}

export const MIXED = '(mixed)';

export function shownWhile(node: Node, when: When): boolean {
  return node.attributes[switchAttribute('visible', when)] !== undefined || !present(node, 'visible');
}

export function visibleChanges(node: Node | null, when: When, shown: boolean): Change[] | string {
  const other: When = when === 'true' ? 'false' : 'true';
  const otherShown = node ? shownWhile(node, other) : true;
  if (!shown && !otherShown) return 'an element hidden while true and while false is never shown: delete it, or hide it in the editor (H)';
  if (shown && otherShown) return WHENS.map((w): Change => [switchAttribute('visible', w), null]);
  return [
    [switchAttribute('visible', when), shown ? '' : null],
    [switchAttribute('visible', other), shown ? null : ''],
  ];
}

export function commandValueProblem(command: CommandDefinition, text: string): string | null {
  const value = text.trim();
  if (command.type === 'bool') return value === 'true' || value === 'false' ? null : `${command.command} takes true or false`;
  if (!PLAIN_NUMBER.test(value)) return `${command.command} takes a number`;
  const n = Number(value);
  const whole = ['int16', 'int32', 'uint16', 'uint32'].includes(command.type);
  if (whole && !Number.isInteger(n)) return `${command.command} is ${command.type}: a whole number`;
  if (command.limits && (n < command.limits[0] || n > command.limits[1])) return `${command.command} accepts ${command.limits[0]} to ${command.limits[1]}`;
  return null;
}

export function commandSummary(c: CommandDefinition): string {
  const limits = c.limits ? ` · ${c.limits[0]} to ${c.limits[1]}${c.unit ? ` ${c.unit}` : ''}` : '';
  return `${c.type}${limits} · needs ${c.requires_role}${c.requires_confirm ? ' · asks to confirm' : ''}`;
}

export function defaultCommandValue(command: CommandDefinition): string {
  if (command.type === 'bool') return 'true';
  if (!command.limits) return '0';
  const [low, high] = command.limits;
  return String(low <= 0 && high >= 0 ? 0 : low);
}

export function companionProblem(attributes: Record<string, string>): string | null {
  const has = (a: string) => attributes[a] !== undefined;
  const needing = NEEDS_TAG.find((a) => has(a) && !has(TAG));
  if (needing) return `${needing} has no ${TAG}`;
  if (has(FILL) !== has(RANGE)) return `${FILL} and ${RANGE} go together`;
  if (has(COMMAND) !== has(COMMAND_VALUE)) return `${COMMAND} and ${COMMAND_VALUE} go together`;
  return null;
}

export function named(nodes: Node[]): string {
  return nodes.length === 1 ? describeNode(nodes[0]) : `${nodes.length} elements`;
}
