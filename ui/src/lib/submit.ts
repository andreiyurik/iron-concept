import { link, post } from './link.svelte';
import type { CommandEntry } from './types';

export type Outcome =
  | { kind: 'journaled'; entry: CommandEntry; refusal: string }
  | { kind: 'unsent'; refusal: string; late: boolean }
  | { kind: 'failed'; refusal: string }
  | { kind: 'unknown'; refusal: string };

interface Answer {
  command?: CommandEntry;
  error?: { code: string; message: string };
  mark?: string;
}

const LATE = 'Nothing was sent: the request reached the server too late. Look at the plant again, then confirm again.';
const SUPERSEDED = 'Nothing was sent: this command was changed since your screen last heard from the server. Look at the value and confirm again.';
export const TOO_SLOW = 'Nothing was sent: the connection is too slow for commands. If something must stop now, use the stop at the equipment.';

export async function submitCommand(command: string, value: number | boolean, requestId: string): Promise<Outcome> {
  if (link.blind) return { kind: 'failed', refusal: 'Not sent: the connection to the server is lost.' };
  try {
    const answer = await post('/api/v1/commands', { command, value, request_id: requestId, confirmed: true, mark: link.mark });
    const body = (await answer.json().catch(() => null)) as Answer | null;
    if (body?.mark) link.mark = body.mark;
    return outcomeOf(answer.status, body);
  } catch (e) {
    return unknown(`No answer from the server (${String(e)})`);
  }
}

function outcomeOf(status: number, body: Answer | null): Outcome {
  const { command, error } = body ?? {};
  if (command) return { kind: 'journaled', entry: command, refusal: error ? `${error.code}: ${error.message}` : '' };
  if (error?.code === 'late') return { kind: 'unsent', refusal: LATE, late: true };
  if (error?.code === 'superseded') return { kind: 'unsent', refusal: SUPERSEDED, late: false };
  if (error?.code === 'outcome_unknown') return unknown('The server cannot read the record of this command');
  if (error) return { kind: 'failed', refusal: `${error.code}: ${error.message}` };
  if (status >= 400 && status < 500) return { kind: 'failed', refusal: `HTTP ${status}: the server sent no readable error.` };
  return unknown(`HTTP ${status} with no readable body`);
}

function unknown(what: string): Outcome {
  const refusal = `${what}: the outcome is unknown, and the command may still be carried out. Confirm repeats this same request and never writes twice; Cancel does not recall it.`;
  return { kind: 'unknown', refusal };
}
