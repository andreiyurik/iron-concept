import { link } from './link.svelte';
import { getInBackground } from './session';
import type { CommandEntry, CommandsView } from './types';

const POLL_MS = 500;

export interface Sent {
  command: string;
  value: number | boolean;
  requestId: string;
}

interface Unanswered {
  sent: Sent;
  entry: CommandEntry | null;
}

type Claim = (entry: CommandEntry) => boolean;

class Unsettled {
  list = $state.raw<Unanswered[]>([]);
  private claims = new Map<string, Claim>();
  private timer: ReturnType<typeof setTimeout> | undefined;

  add(sent: Sent, claim: Claim): void {
    this.claims.set(sent.requestId, claim);
    if (!this.list.some((u) => u.sent.requestId === sent.requestId)) this.list = [...this.list, { sent, entry: null }];
    this.watch(0);
  }

  drop(requestId: string): void {
    this.claims.delete(requestId);
    this.list = this.list.filter((u) => u.sent.requestId !== requestId);
  }

  covers(command: string): boolean {
    return this.list.some((u) => u.sent.command === command && u.entry === null);
  }

  private watch(wait: number): void {
    clearTimeout(this.timer);
    if (this.list.some((u) => !u.entry?.final)) this.timer = setTimeout(() => void this.look(), wait);
  }

  private async look(): Promise<void> {
    const known = link.blind ? [] : await journaled();
    for (const { sent } of this.list) {
      const entry = known.find((c) => c.request_id === sent.requestId);
      if (!entry) continue;
      if (this.claims.get(sent.requestId)?.(entry)) this.drop(sent.requestId);
      else this.list = this.list.map((u) => (u.sent.requestId === sent.requestId ? { sent, entry } : u));
    }
    this.watch(POLL_MS);
  }
}

async function journaled(): Promise<CommandEntry[]> {
  try {
    const answer = await getInBackground('/api/v1/commands');
    return answer.ok ? ((await answer.json()) as CommandsView).commands : [];
  } catch {
    return [];
  }
}

export const unsettled = new Unsettled();
