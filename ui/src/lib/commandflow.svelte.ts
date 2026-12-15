import { submitCommand } from './command';
import { getInBackground } from './session';
import type { CommandEntry } from './types';

interface Pending {
  command: string;
  value: number | boolean;
  requestId: string;
}

const POLL_MS = 500;

export class CommandFlow {
  pending = $state<Pending | null>(null);
  sending = $state(false);
  refusal = $state('');
  entry = $state<CommandEntry | null>(null);
  private timer: ReturnType<typeof setTimeout> | null = null;

  stop(): void {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
  }

  ask = (command: string, value: number | boolean): void => {
    this.stop();
    this.refusal = '';
    this.entry = null;
    this.pending = { command, value, requestId: crypto.randomUUID() };
  };

  cancel(): void {
    this.pending = null;
  }

  private async follow(id: string): Promise<void> {
    let followed: CommandEntry;
    try {
      const answer = await getInBackground(`/api/v1/commands/${encodeURIComponent(id)}`);
      if (!answer.ok) throw new Error(`HTTP ${answer.status}`);
      followed = ((await answer.json()) as { command: CommandEntry }).command;
    } catch {
      if (this.entry?.id === id) this.refusal = 'Cannot read the command record; it is in the command journal.';
      return;
    }
    if (this.entry?.id !== id) return;
    this.entry = followed;
    if (!followed.final) this.timer = setTimeout(() => void this.follow(id), POLL_MS);
  }

  async confirm(): Promise<void> {
    if (!this.pending) return;
    this.sending = true;
    const result = await submitCommand(this.pending.command, this.pending.value, this.pending.requestId);
    this.stop();
    this.refusal = result.refusal;
    this.entry = result.entry;
    if (!result.transportFailed) this.pending = null;
    this.sending = false;
    if (result.entry) void this.follow(result.entry.id);
  }
}
