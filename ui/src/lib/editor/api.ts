import type { Diagnostic } from '../types';
import type { Edit } from './model';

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

export type Answer =
  | { kind: 'accepted'; written: boolean; hash: string }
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

export async function sendEdits(name: string, base: string, edits: Edit[], dryRun: boolean): Promise<Answer> {
  const file = fileOf(name);
  try {
    const answer = await fetch('/api/v1/dev/edits', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ file, base, dry_run: dryRun, edits: edits.map((e) => ({ ...e, file })) }),
      signal: AbortSignal.timeout(ANSWER_WITHIN_MS),
    });
    if (answer.ok) {
      const accepted = await body<{ written: boolean; hash: string }>(answer);
      return accepted ? { kind: 'accepted', ...accepted } : { kind: 'failed', message: `HTTP ${answer.status} with no readable body` };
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
