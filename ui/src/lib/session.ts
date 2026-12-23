export const SESSION_ENDED = 4001;

export const READ_LIMIT_MS = 10_000;

export function getInBackground(path: string): Promise<Response> {
  return fetch(path, { headers: { 'Iron-Background': '1' }, signal: AbortSignal.timeout(READ_LIMIT_MS) });
}

export function sessionEnded(): void {
  location.reload();
}
