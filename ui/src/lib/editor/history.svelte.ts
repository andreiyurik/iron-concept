import { nodeAt } from './model';
import { EditorCore, UNEXPECTED } from './core.svelte';

export class EditorHistory extends EditorCore {
  protected replay(direction: 'undo' | 'redo'): Promise<void> {
    return this.run(async () => {
      const [from, to] = direction === 'undo' ? (['undoStack', 'redoStack'] as const) : (['redoStack', 'undoStack'] as const);
      const step = this[from].at(-1);
      if (!step || this.refusedWhy()) return;
      const name = `${direction} of the ${step.label}`;
      if (this.hash !== (direction === 'undo' ? step.hashAfter : step.hashBefore)) {
        this.discard(`The ${name} was not sent: the file is no longer the one that step was made for`);
        return;
      }
      const edits = direction === 'undo' ? step.undo : step.edits;
      const sent = await this.send(`${direction} of the ${step.label}`, step.target, edits);
      if (sent.kind === 'written') {
        this[from] = this[from].slice(0, -1);
        this[to] = [...this[to], step];
        this.remember(edits);
        const expected = direction === 'undo' ? step.hashBefore : step.hashAfter;
        if (sent.hash !== expected) this.notice = UNEXPECTED(`${direction} of the ${step.label}`);
      }
      if (sent.kind === 'not written' && sent.refused) {
        const d = sent.refused.diagnostics[0];
        this.discard(`The ${name} was refused${d ? ` (${d.code}: ${d.message})` : `: ${sent.refused.message}`}, and nothing was written`);
      }
      await this.settle(sent, edits);
      if (sent.kind === 'written') this.selection = (direction === 'undo' ? step.before : step.after).filter((p) => this.root && nodeAt(this.root, p));
    });
  }

  private discard(why: string): void {
    this.clearHistory();
    this.notice = `${why}. Every other undo and redo step was discarded too, because they no longer match the file.`;
  }

  undo(): Promise<void> {
    return this.replay('undo');
  }

  redo(): Promise<void> {
    return this.replay('redo');
  }
}
