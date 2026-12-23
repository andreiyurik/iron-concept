import { inOrder } from './display';
import { knownOutcome, link, post } from './link.svelte';
import { getInBackground } from './session';
import type { CommandDefinition, CommandsView } from './types';

const OPEN_POLL_MS = 500;
const IDLE_POLL_MS = 3000;

const NOT_SWITCHED: Record<string, string> = {
  late: 'the request reached the server too late. Look at the plant and press again. If this repeats, the connection is too slow: use the controls at the equipment.',
  role: 'switching between automatic and manual needs the operator role.',
  unknown_scope: 'there is no automatic control here any more.',
  journal: 'the server cannot write its journal. Automatic control is as it was.',
};

export class CommandBoard {
  private received = $state<CommandsView | null>(null);
  view = $derived(this.received && { ...this.received, commands: this.received.commands.map(knownOutcome) });
  problem = $state('');
  switchRefusal = $state('');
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
      this.received = { ...view, definitions: inOrder(view.definitions, (def) => def.command) };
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
    this.switchRefusal = '';
    try {
      const answer = await post('/api/v1/manual', { scope, manual, mark: link.mark });
      if (!answer.ok) {
        const { error } = (await answer.json()) as { error?: { code: string; message: string } };
        this.switchRefusal = `Not switched: ${(error && NOT_SWITCHED[error.code]) ?? error?.message ?? `HTTP ${answer.status}`}`;
      }
    } catch (e) {
      this.switchRefusal = `No answer from the server (${String(e)}): it is not known whether the switch was made. Look at what this panel shows after the connection returns.`;
    }
    await this.load();
  }
}
