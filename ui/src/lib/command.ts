import { areaOfTag, formatExact, formatValue, humanize, tagLabel } from './display';
import type { CommandDefinition, CommandEntry, TagInfo, TagState, Words } from './types';

const UNKNOWN_TEXT = 'outcome unknown — the write may or may not have happened; check the process';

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
  return state.quality === 'GOOD' ? text : `${text} ${state.quality}`;
}

export function describe(entry: CommandEntry): string {
  const reason = entry.reason ? ` (${entry.reason})` : '';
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
      return `rejected${reason} — nothing was written`;
    case 'EXPIRED':
      return `expired${reason} — the edge did not execute it`;
    case 'FAILED':
      return entry.outcome_unknown ? UNKNOWN_TEXT : `failed${reason}`;
  }
}

export function unsuccessful(entry: CommandEntry): boolean {
  return entry.outcome_unknown || entry.state === 'FAILED' || entry.state === 'REJECTED' || entry.state === 'EXPIRED';
}

export interface Submitted {
  entry: CommandEntry | null;
  refusal: string;
  transportFailed: boolean;
}

export async function submitCommand(command: string, value: number | boolean, requestId: string): Promise<Submitted> {
  try {
    const answer = await fetch('/api/v1/commands', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ command, value, request_id: requestId, confirmed: true }),
    });
    const body = (await answer.json().catch(() => null)) as { command?: CommandEntry; error?: { code: string; message: string } } | null;
    const clientError = answer.status >= 400 && answer.status < 500;
    if (body === null && !clientError) return unknownOutcome(`HTTP ${answer.status} with no readable body`);
    if (body === null || (!answer.ok && !body.error)) {
      return { entry: null, refusal: `HTTP ${answer.status}: the server sent no readable error.`, transportFailed: false };
    }
    return { entry: body.command ?? null, refusal: body.error ? `${body.error.code}: ${body.error.message}` : '', transportFailed: false };
  } catch (e) {
    return unknownOutcome(`No answer from the server (${String(e)})`);
  }
}

function unknownOutcome(what: string): Submitted {
  const refusal = `${what}: the outcome is unknown. Check the command journal before sending again; Confirm repeats this same request and never writes twice.`;
  return { entry: null, refusal, transportFailed: true };
}
