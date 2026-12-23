import { link } from './link.svelte';
import { getInBackground } from './session';
import type { CommandEntry } from './types';

const KEPT_AS = 'iron-unsettled-commands';
const POLL_MS = 2_000;
const LATER_POLL_MS = 10_000;
const LATER_AFTER_MS = 30_000;

export interface Sent {
  command: string;
  value: number | boolean;
  requestId: string;
}

interface Kept {
  sent: Sent;
  sentAt: number;
  sentBy: string;
}

interface Unanswered extends Kept {
  entry: CommandEntry | null;
}

type Claim = (entry: CommandEntry) => boolean;

function restored(): Kept[] {
  try {
    return JSON.parse(sessionStorage.getItem(KEPT_AS) ?? '[]') as Kept[];
  } catch {
    return [];
  }
}

class Unsettled {
  sender = '';
  private kept = restored();
  list = $state.raw<Unanswered[]>(this.kept.map((k) => ({ ...k, entry: null })));
  private claims = new Map<string, Claim>();
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor() {
    this.watch(POLL_MS);
  }

  begin(sent: Sent): void {
    if (this.kept.some((k) => k.sent.requestId === sent.requestId)) return;
    this.keep([...this.kept, { sent, sentAt: Date.now(), sentBy: this.sender }]);
  }

  add(sent: Sent, claim: Claim): void {
    this.begin(sent);
    this.claims.set(sent.requestId, claim);
    if (!this.names(sent.requestId)) {
      this.list = [...this.list, ...this.kept.filter((k) => k.sent.requestId === sent.requestId).map((k) => ({ ...k, entry: null }))];
    }
    this.watch(0);
  }

  drop(requestId: string): void {
    this.claims.delete(requestId);
    this.keep(this.kept.filter((k) => k.sent.requestId !== requestId));
    this.list = this.list.filter((u) => u.sent.requestId !== requestId);
  }

  names(requestId: string): boolean {
    return this.list.some((u) => u.sent.requestId === requestId);
  }

  covers(command: string): boolean {
    return this.list.some((u) => u.sent.command === command && u.entry === null);
  }

  private keep(kept: Kept[]): void {
    this.kept = kept;
    try {
      sessionStorage.setItem(KEPT_AS, JSON.stringify(kept));
    } catch {
      return;
    }
  }

  private watch(wait: number): void {
    clearTimeout(this.timer);
    if (this.list.some((u) => !u.entry?.final)) this.timer = setTimeout(() => void this.look(), wait);
  }

  private async look(): Promise<void> {
    if (!link.blind) await Promise.all(this.list.filter((u) => !u.entry?.final).map((u) => this.ask(u.sent.requestId)));
    const recent = this.list.some((u) => !u.entry?.final && Date.now() - u.sentAt < LATER_AFTER_MS);
    this.watch(recent ? POLL_MS : LATER_POLL_MS);
  }

  private async ask(requestId: string): Promise<void> {
    const entry = await journaled(requestId);
    if (!entry) return;
    if (this.claims.get(requestId)?.(entry)) this.drop(requestId);
    else this.list = this.list.map((u) => (u.sent.requestId === requestId ? { ...u, entry } : u));
  }
}

async function journaled(requestId: string): Promise<CommandEntry | null> {
  try {
    const answer = await getInBackground(`/api/v1/requests/${encodeURIComponent(requestId)}`);
    return answer.ok ? ((await answer.json()) as { command: CommandEntry }).command : null;
  } catch {
    return null;
  }
}

export const unsettled = new Unsettled();
