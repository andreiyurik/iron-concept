import { getInBackground } from './session';
import type { CommandDefinition, CommandsView } from './types';

const OPEN_POLL_MS = 500;
const IDLE_POLL_MS = 3000;

export class CommandBoard {
  view = $state<CommandsView | null>(null);
  problem = $state('');
  private users = 0;
  private halt: () => void = () => {};

  load = async (): Promise<boolean> => {
    try {
      const answer = await getInBackground('/api/v1/commands');
      if (!answer.ok) throw new Error(`HTTP ${answer.status}`);
      this.view = (await answer.json()) as CommandsView;
      this.problem = '';
      return true;
    } catch (e) {
      this.problem = `Cannot read the command journal (${String(e)}); retrying.`;
      return false;
    }
  };

  definition(command: string): CommandDefinition | null {
    return this.view?.definitions.find((d) => d.command === command) ?? null;
  }

  refusal(command: string): string {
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
    const poll = async (): Promise<void> => {
      await this.load();
      if (stopped) return;
      const open = (this.view?.commands ?? []).some((c) => !c.final);
      timer = setTimeout(() => void poll(), open ? OPEN_POLL_MS : IDLE_POLL_MS);
    };
    void poll();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }

  async setManual(scope: string, manual: boolean): Promise<void> {
    this.problem = '';
    try {
      const answer = await fetch('/api/v1/manual', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ scope, manual }),
      });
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
