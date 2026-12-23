import { link, post } from './link.svelte';
import type { CommandEntry } from './types';

export interface Submitted {
  entry: CommandEntry | null;
  refusal: string;
  transportFailed: boolean;
  outcomeUnknown?: boolean;
  arrivedLate?: boolean;
  serverFailed?: boolean;
}

export async function submitCommand(command: string, value: number | boolean, requestId: string): Promise<Submitted> {
  if (link.blind) return { entry: null, refusal: 'Not sent: the connection to the server is lost.', transportFailed: true };
  try {
    const answer = await post('/api/v1/commands', { command, value, request_id: requestId, confirmed: true, mark: link.mark });
    const body = (await answer.json().catch(() => null)) as { command?: CommandEntry; error?: { code: string; message: string } } | null;
    if (body?.error?.code === 'outcome_unknown') return unknownOutcome('The server cannot read the record of this command');
    if (body?.error?.code === 'late') {
      return { entry: null, refusal: 'Nothing was sent: the request reached the server too late. Look at the plant again; Confirm sends it now.', transportFailed: true, arrivedLate: true };
    }
    const clientError = answer.status >= 400 && answer.status < 500;
    if (body === null && !clientError) return unknownOutcome(`HTTP ${answer.status} with no readable body`);
    if (body === null || (!answer.ok && !body.error)) {
      return { entry: null, refusal: `HTTP ${answer.status}: the server sent no readable error.`, transportFailed: false };
    }
    return { entry: body.command ?? null, refusal: body.error ? `${body.error.code}: ${body.error.message}` : '', transportFailed: false, serverFailed: answer.status >= 500 };
  } catch (e) {
    return unknownOutcome(`No answer from the server (${String(e)})`);
  }
}

function unknownOutcome(what: string): Submitted {
  const refusal = `${what}: the outcome is unknown, and the command may still be carried out. Confirm repeats this same request and never writes twice; Cancel does not recall it.`;
  return { entry: null, refusal, transportFailed: true, outcomeUnknown: true };
}
