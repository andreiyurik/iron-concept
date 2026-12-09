export const SESSION_ENDED = 4001;

export function getInBackground(path: string): Promise<Response> {
  return fetch(path, { headers: { 'Iron-Background': '1' } });
}

export function sessionEnded(): void {
  location.reload();
}
