import { nodeAt } from './model';
import { EditorCore, UNEXPECTED } from './core.svelte';

export class EditorHistory extends EditorCore {
  protected replay(direction: 'undo' | 'redo'): Promise<void> {
    return this.run(async () => {
      const [from, to] = direction === 'undo' ? (['undoStack', 'redoStack'] as const) : (['redoStack', 'undoStack'] as const);
      const step = this[from].at(-1);
      if (!step || this.refusedWhy()) return;
      const edits = direction === 'undo' ? step.undo : step.edits;
      const sent = await this.send(`${direction} of the ${step.label}`, step.target, edits);
      if (sent.kind === 'written') {
        this[from] = this[from].slice(0, -1);
        this[to] = [...this[to], step];
        this.remember(edits);
        const expected = direction === 'undo' ? step.hashBefore : step.hashAfter;
        if (sent.hash !== expected) this.notice = UNEXPECTED(`${direction} of the ${step.label}`);
      }
      await this.settle(sent, edits);
      if (sent.kind === 'written') this.selection = (direction === 'undo' ? step.before : step.after).filter((p) => this.root && nodeAt(this.root, p));
    });
  }

  undo(): Promise<void> {
    return this.replay('undo');
  }

  redo(): Promise<void> {
    return this.replay('redo');
  }
}
