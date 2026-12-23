import type { AlarmView, CommandStateName, Lifecycle, TagInfo, TagState } from './types';

const ACRONYMS = new Set(['ph', 'ec', 'pid', 'plc', 'vpd', 'hvac', 'vfd', 'rtc', 'ntp']);
const LETTERS_THEN_DIGITS = /^[a-z]{1,3}\d+$/;

const FINEST = 6;
const UNDECLARED_DECIMALS = 2;
const MOST_DECIMALS = 20;

const styles = new Map<string, Intl.NumberFormat>();

function written(value: number, least: number, most: number): string {
  const key = `${least}/${most}`;
  const style = styles.get(key) ?? new Intl.NumberFormat('en', { minimumFractionDigits: least, maximumFractionDigits: most });
  styles.set(key, style);
  return style.format(Number(value.toFixed(most)) || 0);
}

export function formatReading(value: number, tag: TagInfo | undefined): string {
  const limits = (tag?.alarms ?? []).map((a) => a.limit).filter((limit) => limit !== value);
  let most = tag?.decimals ?? UNDECLARED_DECIMALS;
  while (most < MOST_DECIMALS && limits.includes(Number(value.toFixed(most)) || 0)) most++;
  return written(value, tag?.decimals ?? 0, most);
}

export function formatExact(value: number): string {
  const text = written(value, 0, FINEST);
  return Number(text.replaceAll(',', '')) === value ? text : String(value);
}

export const STATE_WORDS: Record<Lifecycle, string> = {
  NORMAL: 'Normal',
  UNACK_ACTIVE: 'Active, unacknowledged',
  ACK_ACTIVE: 'Active, acknowledged',
  UNACK_RTN: 'Returned to normal, unacknowledged',
};

export const COMMAND_STATE_WORDS: Record<CommandStateName, string> = {
  ISSUED: 'Sent',
  DELIVERED: 'Delivered',
  EXECUTED: 'Written',
  CONFIRMED: 'Confirmed',
  REJECTED: 'Rejected',
  FAILED: 'Failed',
  EXPIRED: 'Expired',
};

export const PRIORITY_NAMES: Record<number, string> = { 1: 'Critical', 2: 'High', 3: 'Medium', 4: 'Low' };

function word(text: string): string {
  return ACRONYMS.has(text) || LETTERS_THEN_DIGITS.test(text) ? text.toUpperCase() : text;
}

export function humanize(segment: string): string {
  const text = segment.split('_').map(word).join(' ');
  return text.charAt(0).toUpperCase() + text.slice(1);
}

export function titled(name: string, title: string | null | undefined): string {
  return title && title !== name ? title : humanize(name);
}

const numberedNames = new Intl.Collator('en', { numeric: true });

export function compareNames(a: string, b: string): number {
  const [left, right] = [a.split('.'), b.split('.')];
  const differing = left.findIndex((segment, i) => segment !== right[i]);
  if (differing === -1) return left.length - right.length;
  const [ours, theirs] = [left[differing], right[differing]];
  if (theirs === undefined) return 1;
  return numberedNames.compare(ours, theirs) || (ours < theirs ? -1 : 1);
}

export function inOrder<T>(list: readonly T[], nameOf: (item: T) => string): T[] {
  return [...list].sort((a, b) => compareNames(nameOf(a), nameOf(b)));
}

export function tagLabel(path: string): string {
  return humanize(path.slice(path.lastIndexOf('.') + 1));
}

export function formatValue(state: TagState | null | undefined, tag: TagInfo | undefined): string {
  if (!state || state.quality === 'BAD' || state.value === null) return '—';
  if (typeof state.value === 'boolean') return state.value ? 'true' : 'false';
  return formatReading(state.value, tag);
}

export function formatLimit(limit: number | null, tag: TagInfo | undefined): string {
  if (limit === null) return '';
  const text = formatExact(limit);
  return tag?.unit ? `${text} ${tag.unit}` : text;
}

export function limitOf(tag: TagInfo | undefined, alarm: string): number | null {
  return tag?.alarms.find((a) => a.name === alarm)?.limit ?? null;
}

export function clockTime(ts: number): string {
  return new Date(ts).toLocaleTimeString('en-GB');
}

function day(ts: number): string {
  return new Date(ts).toLocaleDateString('en-CA');
}

export function axisTime(ts: number, previous: number | null, now = Date.now()): string {
  const time = clockTime(ts).slice(0, 5);
  const newDay = previous === null || day(previous) !== day(ts);
  return newDay && day(ts) !== day(now) ? `${time}\n${day(ts)}` : time;
}

export function dateTime(ts: number, now = Date.now()): string {
  return day(ts) === day(now) ? clockTime(ts) : `${day(ts)} ${clockTime(ts)}`;
}

export function outstanding(alarms: AlarmView[]): AlarmView[] {
  return alarms.filter((a) => a.state !== 'NORMAL' && a.annunciated);
}

export function alarmKey(a: { tag: string; alarm: string }): string {
  return `${a.tag}/${a.alarm}`;
}

export function areaOfTag(path: string): string {
  return path.split('.')[0];
}

export function listedAlarms(alarms: AlarmView[]): AlarmView[] {
  return alarms
    .filter((a) => a.state !== 'NORMAL' || !a.annunciated)
    .sort(
      (a, b) =>
        Number(b.unacknowledged) - Number(a.unacknowledged) ||
        a.priority - b.priority ||
        (b.since ?? 0) - (a.since ?? 0) ||
        compareNames(alarmKey(a), alarmKey(b)),
    );
}

export interface PriorityCount {
  priority: number;
  total: number;
  unacknowledged: boolean;
}

export function countByPriority(alarms: AlarmView[]): PriorityCount[] {
  return [1, 2, 3, 4]
    .map((priority) => {
      const ofPriority = alarms.filter((a) => a.priority === priority);
      return { priority, total: ofPriority.length, unacknowledged: ofPriority.some((a) => a.unacknowledged) };
    })
    .filter((c) => c.total > 0);
}

export function mostUrgent(alarms: AlarmView[]): AlarmView | null {
  const [first] = [...alarms].sort(
    (a, b) => Number(b.unacknowledged) - Number(a.unacknowledged) || a.priority - b.priority || (b.since ?? 0) - (a.since ?? 0),
  );
  return first ?? null;
}

export function sentence(text: string): string {
  const start = text.charAt(0).toUpperCase() + text.slice(1);
  return /[.!?]$/.test(start) ? start : `${start}.`;
}

export function invented(state: TagState, tag: TagInfo | undefined): boolean {
  return state.quality === 'UNCERTAIN' && tag?.simulated === true && !state.last_known;
}

export function qualityText(state: TagState | null, tag: TagInfo | undefined): string {
  if (state === null) return 'UNKNOWN';
  return invented(state, tag) ? 'UNCERTAIN · SIMULATED' : state.quality;
}
