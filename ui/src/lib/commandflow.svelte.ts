import { knownOutcome } from './link.svelte';
import { getInBackground } from './session';
import { submitCommand } from './submit';
import type { CommandEntry } from './types';
import { type Sent, unsettled } from './unsettled.svelte';

const POLL_MS = 500;
const RETRY_MS = 2000;
const UNREADABLE = 'Cannot read the command record; retrying. It is in the command journal.';

export class CommandFlow {
  pending = $state<Sent | null>(null);
  sending = $state(false);
  refusal = $state('');
  private received = $state<CommandEntry | null>(null);
  entry = $derived(this.received && knownOutcome(this.received));
  private closed = false;
  private timer: ReturnType<typeof setTimeout> | null = null;

  close(): void {
    this.closed = true;
    this.stop();
  }

  stop(): void {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
  }

  ask = (command: string, value: number | boolean): void => {
    if (this.pending || this.sending) return;
    this.stop();
    this.refusal = '';
    this.received = null;
    this.pending = { command, value, requestId: crypto.randomUUID() };
  };

  cancel(): void {
    this.pending = null;
    this.refusal = '';
  }

  private async follow(id: string): Promise<void> {
    let followed: CommandEntry;
    try {
      const answer = await getInBackground(`/api/v1/commands/${encodeURIComponent(id)}`);
      if (answer.status === 404) {
        if (this.received?.id === id) this.refusal = 'The server has no record of this command: its outcome is unknown. Check the equipment.';
        return;
      }
      if (!answer.ok) throw new Error(`HTTP ${answer.status}`);
      followed = ((await answer.json()) as { command: CommandEntry }).command;
    } catch {
      if (this.closed || this.received?.id !== id) return;
      this.refusal = UNREADABLE;
      this.timer = setTimeout(() => void this.follow(id), RETRY_MS);
      return;
    }
    if (this.closed || this.received?.id !== id) return;
    this.received = followed;
    if (this.refusal === UNREADABLE) this.refusal = '';
    if (!followed.final) this.timer = setTimeout(() => void this.follow(id), POLL_MS);
  }

  private learn(sent: Sent, entry: CommandEntry): boolean {
    if (this.closed || this.pending?.requestId !== sent.requestId) return false;
    this.pending = null;
    this.refusal = '';
    this.received = entry;
    void this.follow(entry.id);
    return true;
  }

  async confirm(): Promise<void> {
    if (!this.pending || this.sending) return;
    const sent = this.pending;
    this.sending = true;
    const result = await submitCommand(sent.command, sent.value, sent.requestId);
    this.stop();
    this.refusal = result.refusal;
    this.received = result.entry;
    this.sending = false;
    if (result.transportFailed) {
      if (result.arrivedLate) unsettled.drop(sent.requestId);
      if (result.outcomeUnknown) unsettled.add(sent, (entry) => this.learn(sent, entry));
      return;
    }
    if (!result.serverFailed) unsettled.drop(sent.requestId);
    this.pending = null;
    if (result.entry) void this.follow(result.entry.id);
  }
}
