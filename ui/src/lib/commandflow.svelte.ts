import { shown } from './command';
import { knownOutcome } from './link.svelte';
import { getInBackground } from './session';
import { submitCommand, TOO_SLOW } from './submit';
import type { CommandEntry } from './types';
import { type Sent, unsettled } from './unsettled.svelte';

const POLL_MS = 500;
const RETRY_MS = 2000;
const UNREADABLE = 'Cannot read the command record; retrying. It is in the command journal.';

export class CommandFlow {
  pending = $state<Sent | null>(null);
  refusals = $state<Record<string, string>>({});
  private inFlight = $state.raw<Sent[]>([]);
  sending = $derived(this.inFlight.some((s) => s.requestId === this.pending?.requestId));
  about = $state<string | null>(null);
  private received = $state<CommandEntry | null>(null);
  entry = $derived(this.received && knownOutcome(this.received));
  private refused = $state.raw<{ id: string; refusal: string } | null>(null);
  private lateInARow = 0;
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

  tells(entry: CommandEntry): boolean {
    return this.refused?.id === entry.id && this.refused.refusal === this.refusals[entry.command];
  }

  blocks(command: string, value: number | boolean): boolean {
    return value !== false && this.inFlight.some((s) => s.command === command);
  }

  ask = (command: string, value: number | boolean): void => {
    const waiting = this.pending;
    if (this.blocks(command, value) || (waiting?.command === command && waiting.value === value)) return;
    this.stop();
    if (waiting && unsettled.names(waiting.requestId)) this.refusals[waiting.command] = '';
    this.about = command;
    this.refusals[command] = '';
    this.received = null;
    this.pending = { command, value, requestId: crypto.randomUUID() };
  };

  cancel(): void {
    if (this.pending) this.refusals[this.pending.command] = '';
    this.pending = null;
  }

  private async follow(id: string): Promise<void> {
    let followed: CommandEntry;
    try {
      const answer = await getInBackground(`/api/v1/commands/${encodeURIComponent(id)}`);
      if (answer.status === 404) {
        if (this.received?.id === id) this.refusals[this.received.command] = 'The server has no record of this command: its outcome is unknown. Check the equipment.';
        return;
      }
      if (!answer.ok) throw new Error(`HTTP ${answer.status}`);
      followed = ((await answer.json()) as { command: CommandEntry }).command;
    } catch {
      if (this.closed || this.received?.id !== id) return;
      this.refusals[this.received.command] = UNREADABLE;
      this.timer = setTimeout(() => void this.follow(id), RETRY_MS);
      return;
    }
    if (this.closed || this.received?.id !== id) return;
    this.received = followed;
    if (this.refusals[followed.command] === UNREADABLE) this.refusals[followed.command] = '';
    if (!followed.final) this.timer = setTimeout(() => void this.follow(id), POLL_MS);
  }

  private learn(sent: Sent, entry: CommandEntry): boolean {
    if (this.closed || !this.holds(sent)) return false;
    this.pending = null;
    this.refusals[sent.command] = '';
    this.received = entry;
    void this.follow(entry.id);
    return true;
  }

  private holds(sent: Sent): boolean {
    return this.pending?.requestId === sent.requestId;
  }

  private explain(sent: Sent, refusal: string): void {
    const overtaken = !this.holds(sent) && this.about === sent.command;
    this.refusals[sent.command] = overtaken && refusal ? `The earlier ${shown(sent.value, null)}: ${refusal}` : refusal;
  }

  async confirm(): Promise<void> {
    if (!this.pending || this.sending) return;
    const sent = this.pending;
    this.inFlight = [...this.inFlight, sent];
    this.stop();
    this.received = null;
    unsettled.begin(sent);
    const outcome = await submitCommand(sent.command, sent.value, sent.requestId);
    this.inFlight = this.inFlight.filter((s) => s !== sent);
    const current = this.holds(sent);
    this.lateInARow = outcome.kind === 'unsent' && outcome.late ? this.lateInARow + 1 : 0;
    switch (outcome.kind) {
      case 'unknown':
        unsettled.add(sent, (entry) => this.learn(sent, entry));
        if (current) this.explain(sent, outcome.refusal);
        return;
      case 'failed': {
        const unknown = unsettled.names(sent.requestId);
        if (!unknown) unsettled.drop(sent.requestId);
        this.explain(sent, unknown ? `${outcome.refusal} The outcome of the earlier attempt is still unknown: it may still be carried out.` : outcome.refusal);
        return;
      }
      case 'unsent':
        unsettled.drop(sent.requestId);
        this.explain(sent, this.lateInARow > 1 ? TOO_SLOW : outcome.refusal);
        return;
      case 'journaled':
        unsettled.drop(sent.requestId);
        if (current || outcome.refusal) this.explain(sent, outcome.refusal);
        if (!current) return;
        this.pending = null;
        this.received = outcome.entry;
        this.refused = outcome.refusal ? { id: outcome.entry.id, refusal: outcome.refusal } : null;
        void this.follow(outcome.entry.id);
    }
  }
}
