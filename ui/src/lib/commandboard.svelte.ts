import { getInBackground } from './session';
import type { CommandsView } from './types';

const OPEN_POLL_MS = 500;
const IDLE_POLL_MS = 3000;

export class CommandBoard {
  view = $state<CommandsView | null>(null);
  problem = $state('');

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

  start(): () => void {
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
