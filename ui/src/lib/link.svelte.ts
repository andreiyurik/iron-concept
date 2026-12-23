import type { CommandEntry, Point, TagState } from './types';

export const SILENCE_MS = 6000;
export const LOADING_LIMIT_MS = 30_000;

class Link {
  blind = $state(true);
  lastKnown = $state<number | null>(null);
  epoch = $state(0);
  mark: string | undefined;
  private controller = new AbortController();

  get signal(): AbortSignal {
    return this.controller.signal;
  }

  open(): void {
    if (!this.blind) return;
    if (this.lastKnown !== null) this.epoch++;
    this.controller = new AbortController();
    this.blind = false;
  }

  lose(lastKnown: number | null): void {
    if (this.blind) return;
    this.lastKnown = lastKnown;
    this.blind = true;
    this.controller.abort(new Error('the connection was lost'));
  }
}

export const link = new Link();

export function post(path: string, body: unknown): Promise<Response> {
  if (link.blind) return Promise.reject(new Error('not sent, the connection to the server is lost'));
  return fetch(path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
    signal: link.signal,
  });
}

export function knownStates(states: Record<string, TagState | null>): Record<string, TagState | null> {
  if (!link.blind) return states;
  return Object.fromEntries(
    Object.entries(states).map(([path, state]) => [path, state?.quality === 'GOOD' ? { ...state, quality: 'UNCERTAIN' as const } : state]),
  );
}

export function knownSeries(series: Record<string, Point[]>): Record<string, Point[]> {
  return link.blind && link.lastKnown !== null ? endedAt(series, link.lastKnown) : series;
}

export function endedAt(series: Record<string, Point[]>, until: number): Record<string, Point[]> {
  return Object.fromEntries(Object.entries(series).map(([path, points]) => [path, [...points, { ts: Math.max(until, points.at(-1)?.ts ?? until), value: null }]]));
}

export function knownOutcome(entry: CommandEntry): CommandEntry {
  return link.blind && !entry.final ? { ...entry, outcome_unknown: true } : entry;
}
