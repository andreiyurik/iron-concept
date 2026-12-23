export const SESSION_ENDED = 4001;

export const READ_LIMIT_MS = 10_000;

export function getInBackground(path: string, limit = READ_LIMIT_MS): Promise<Response> {
  return fetch(path, { headers: { 'Iron-Background': '1' }, signal: AbortSignal.timeout(limit) });
}

export function sessionEnded(): void {
  location.reload();
}
