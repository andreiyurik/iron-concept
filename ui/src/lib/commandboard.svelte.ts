import { knownOutcome, link, post } from './link.svelte';
import { getInBackground } from './session';
import type { CommandDefinition, CommandsView } from './types';

const OPEN_POLL_MS = 500;
const IDLE_POLL_MS = 3000;

export class CommandBoard {
  private received = $state<CommandsView | null>(null);
  view = $derived(this.received && { ...this.received, commands: this.received.commands.map(knownOutcome) });
  problem = $state('');
  private reads = 0;
  private users = 0;
  private halt: () => void = () => {};

  load = async (): Promise<boolean> => {
    const mine = ++this.reads;
    try {
      const answer = await getInBackground('/api/v1/commands');
      if (!answer.ok) throw new Error(`HTTP ${answer.status}`);
      const view = (await answer.json()) as CommandsView;
      if (mine !== this.reads) return true;
      this.received = view;
      this.problem = '';
      return true;
    } catch (e) {
      if (mine === this.reads) this.problem = `Cannot read the command journal (${String(e)}); retrying.`;
      return false;
    }
  };

  definition(command: string): CommandDefinition | null {
    return this.view?.definitions.find((d) => d.command === command) ?? null;
  }

  refusal(command: string): string {
    if (link.blind) return 'No live data: nothing can be sent.';
    if (this.problem) return this.problem;
    if (!this.view) return 'Reading the commands…';
    if (!this.view.enabled) return this.view.reason ?? 'Commands are not enabled.';
    const def = this.definition(command);
    if (!def) return 'The server has no such command.';
    return def.allowed ? '' : `This command needs the ${def.requires_role} role.`;
  }

  start(): () => void {
    this.users += 1;
    if (this.users === 1) this.halt = this.follow();
    let released = false;
    return () => {
      if (released) return;
      released = true;
      this.users -= 1;
      if (this.users === 0) this.halt();
    };
  }

  private follow(): () => void {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let stopped = false;
    let polls = 0;
    const poll = async (): Promise<void> => {
      const mine = ++polls;
      clearTimeout(timer);
      await this.load();
      if (stopped || mine !== polls) return;
      const open = (this.view?.commands ?? []).some((c) => !c.final);
      timer = setTimeout(() => void poll(), open ? OPEN_POLL_MS : IDLE_POLL_MS);
    };
    const unfollow = $effect.root(() => {
      $effect(() => {
        void link.epoch;
        void poll();
      });
    });
    return () => {
      stopped = true;
      unfollow();
      clearTimeout(timer);
    };
  }

  async setManual(scope: string, manual: boolean): Promise<void> {
    this.problem = '';
    try {
      const answer = await post('/api/v1/manual', { scope, manual, mark: link.mark });
      if (!answer.ok) {
        const body = (await answer.json()) as { error?: { code: string; message: string } };
        this.problem = body.error ? `${body.error.code}: ${body.error.message}` : `HTTP ${answer.status}`;
      }
    } catch (e) {
      this.problem = `No answer from the server (${String(e)}); manual mode may not have changed.`;
    }
    await this.load();
  }
}
