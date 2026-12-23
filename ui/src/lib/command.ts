import { areaOfTag, formatExact, formatValue, humanize, qualityText, sentence, tagLabel } from './display';
import type { CommandDefinition, CommandEntry, TagInfo, TagState, Words } from './types';

const UNKNOWN_TEXT = 'outcome unknown — the write may or may not have happened; check the process';
const UNFOLLOWED_TEXT = 'outcome unknown while the connection is lost — the write may still happen; check the process';

export function shown(value: number | boolean | null | undefined, unit: string | null): string {
  if (value === null || value === undefined) return '—';
  if (typeof value === 'boolean') return value ? 'On' : 'Off';
  const text = formatExact(value);
  return unit ? `${text} ${unit}` : text;
}

export function commandLabel(command: string): string {
  return `${humanize(areaOfTag(command))} · ${tagLabel(command)}`;
}

export function feedbackText(
  def: CommandDefinition,
  states: Record<string, TagState | null>,
  tags: Map<string, TagInfo>,
  words?: Map<string, Words>,
): string {
  const path = def.feedback_tag;
  if (!path) return '—';
  const state = states[path];
  if (state?.quality === 'BAD') return 'BAD';
  if (!state || state.value === null) return 'UNKNOWN';
  const reading = formatValue(state, tags.get(path));
  const text = typeof state.value === 'boolean' ? (words?.get(path)?.[`${state.value}`] ?? shown(state.value, null)) : def.unit ? `${reading} ${def.unit}` : reading;
  return state.quality === 'GOOD' ? text : `${text} ${qualityText(state, tags.get(path))}`;
}

export function describe(entry: CommandEntry, told = ''): string {
  if (entry.outcome_unknown && !entry.final) return UNFOLLOWED_TEXT;
  const why = entry.explanation && sentence(entry.explanation);
  const reason = why && why !== told ? `. ${why}` : '';
  switch (entry.state) {
    case 'ISSUED':
      return 'sent — waiting for the edge';
    case 'DELIVERED':
      return 'delivered — writing to the device';
    case 'EXECUTED':
      if (entry.events.some((e) => e.reason === 'readback_failed')) {
        return 'read-back failed — the write may have happened; awaiting feedback';
      }
      return entry.final ? 'written and read back' : 'written — awaiting feedback';
    case 'CONFIRMED':
      return 'succeeded — the feedback reached the new value';
    case 'REJECTED':
      return `rejected — nothing was written${reason}`;
    case 'EXPIRED':
      return `expired — nothing was written${reason}`;
    case 'FAILED':
      return entry.outcome_unknown ? UNKNOWN_TEXT : `failed${reason}`;
  }
}

export function unsuccessful(entry: CommandEntry): boolean {
  return entry.outcome_unknown || entry.state === 'FAILED' || entry.state === 'REJECTED' || entry.state === 'EXPIRED';
}
