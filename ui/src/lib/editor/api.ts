import { inOrder, titled } from '../display';
import type { CommandDefinition, Diagnostic } from '../types';
import type { Edit, Served } from './model';

export interface Opened {
  name: string;
  text: string;
  hash: string;
}

export type Read =
  | { kind: 'opened'; mimic: Opened }
  | { kind: 'invalid'; message: string; diagnostics: Diagnostic[] }
  | { kind: 'missing'; message: string }
  | { kind: 'unavailable'; message: string }
  | { kind: 'failed'; message: string };

export interface Checked {
  hash: string;
}

export type Applied = 'in_place' | 'unchanged' | 'superseded' | 'not_applied' | 'restarting';

const APPLIED: readonly string[] = ['in_place', 'unchanged', 'superseded', 'not_applied', 'restarting'];

export interface Written {
  hash: string;
  text: string;
  applied: Applied;
  served: Served | null;
}

export type Answer<T> =
  | ({ kind: 'accepted' } & T)
  | { kind: 'refused'; message: string; diagnostics: Diagnostic[] }
  | { kind: 'stale'; message: string }
  | { kind: 'failed'; message: string };

interface Refusal {
  error?: { code: string; message: string };
  diagnostics?: Diagnostic[];
}

export const ANSWER_WITHIN_MS = 10_000;

function unanswered(e: unknown): string {
  return e instanceof DOMException && e.name === 'TimeoutError' ? `no answer within ${ANSWER_WITHIN_MS / 1000} s` : `no answer from the server (${String(e)})`;
}

export function fileOf(name: string): string {
  return `config/mimics/${name}.svg`;
}

async function body<T>(answer: Response): Promise<T | null> {
  return (await answer.json().catch(() => null)) as T | null;
}

function failure(answer: Response, refusal: Refusal | null): string {
  return refusal?.error ? `${refusal.error.code}: ${refusal.error.message}` : `HTTP ${answer.status}`;
}

export async function readMimic(name: string): Promise<Read> {
  try {
    const answer = await fetch(`/api/v1/dev/mimics/${encodeURIComponent(name)}`, { headers: { 'Iron-Background': '1' }, signal: AbortSignal.timeout(ANSWER_WITHIN_MS) });
    if (answer.ok) {
      const mimic = await body<Opened>(answer);
      return mimic ? { kind: 'opened', mimic } : { kind: 'failed', message: 'the server sent no readable mimic' };
    }
    const refusal = await body<Refusal>(answer);
    const code = refusal?.error?.code;
    if (code === 'invalid_mimic') return { kind: 'invalid', message: refusal?.error?.message ?? '', diagnostics: refusal?.diagnostics ?? [] };
    if (code === 'unknown_mimic') return { kind: 'missing', message: failure(answer, refusal) };
    if (code === 'not_found') return { kind: 'unavailable', message: 'This server is not iron dev: the editor runs only under iron dev, which always runs the simulator.' };
    return { kind: 'failed', message: failure(answer, refusal) };
  } catch (e) {
    return { kind: 'failed', message: unanswered(e) };
  }
}

async function postEdits<T>(name: string, base: string | null, edits: (Edit | { op: 'add'; page: [number, number] })[], dryRun: boolean, read: (accepted: Partial<T> | null) => T | null): Promise<Answer<T>> {
  const file = fileOf(name);
  try {
    const answer = await fetch('/api/v1/dev/edits', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ file, base, dry_run: dryRun, edits: edits.map((e) => ({ ...e, file })) }),
      signal: AbortSignal.timeout(ANSWER_WITHIN_MS),
    });
    if (answer.ok) {
      const accepted = read(await body<Partial<T>>(answer));
      return accepted ? { kind: 'accepted', ...accepted } : { kind: 'failed', message: `HTTP ${answer.status} without a readable answer` };
    }
    const refusal = await body<Refusal>(answer);
    const message = failure(answer, refusal);
    if (refusal?.error?.code === 'stale_file') return { kind: 'stale', message: refusal.error.message };
    if (refusal?.error?.code === 'invalid_edit') return { kind: 'refused', message, diagnostics: refusal.diagnostics ?? [] };
    return { kind: 'failed', message };
  } catch (e) {
    return { kind: 'failed', message: unanswered(e) };
  }
}

export function checkEdits(name: string, base: string, edits: Edit[]): Promise<Answer<Checked>> {
  return postEdits<Checked>(name, base, edits, true, (a) => (typeof a?.hash === 'string' ? { hash: a.hash } : null));
}

function servedOf(value: unknown): Served | null {
  const served = value as Partial<Served> | null | undefined;
  return typeof served?.generation === 'number' && typeof served.config === 'string' ? { generation: served.generation, config: served.config } : null;
}

export function createMimic(name: string, page: [number, number], dryRun: boolean): Promise<Answer<Checked>> {
  return postEdits<Checked>(name, null, [{ op: 'add', page }], dryRun, (a) => (typeof a?.hash === 'string' ? { hash: a.hash } : null));
}

export interface Listed {
  name: string;
  title: string;
}

export async function listMimics(): Promise<Listed[] | string> {
  try {
    const answer = await fetch('/api/v1/mimics', { headers: { 'Iron-Background': '1' }, signal: AbortSignal.timeout(ANSWER_WITHIN_MS) });
    if (!answer.ok) return `HTTP ${answer.status}`;
    const { mimics } = (await answer.json()) as { mimics: Listed[] };
    return inOrder(mimics, (mimic) => mimic.name).map(({ name, title }) => ({ name, title: titled(name, title) }));
  } catch (e) {
    return unanswered(e);
  }
}

export async function listCommands(): Promise<CommandDefinition[] | string> {
  try {
    const answer = await fetch('/api/v1/commands', { headers: { 'Iron-Background': '1' }, signal: AbortSignal.timeout(ANSWER_WITHIN_MS) });
    if (!answer.ok) return `HTTP ${answer.status}`;
    return inOrder(((await answer.json()) as { definitions: CommandDefinition[] }).definitions, (def) => def.command);
  } catch (e) {
    return unanswered(e);
  }
}

export function writeEdits(name: string, base: string, edits: Edit[]): Promise<Answer<Written>> {
  return postEdits<Written>(name, base, edits, false, (a) =>
    typeof a?.hash === 'string' && typeof a.text === 'string' && APPLIED.includes(a.applied ?? '')
      ? { hash: a.hash, text: a.text, applied: a.applied as Applied, served: servedOf(a.served) }
      : null,
  );
}
