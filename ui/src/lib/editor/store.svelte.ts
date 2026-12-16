import { checkEdits } from './api';
import { deltaInto, invert, type Box, type Offset, type Point } from './geometry';
import { bindEdit, describeNode, key, moveEdits, movable, nodeAt, same, type AttributeEdit, type Node } from './model';
import { lockedNotice, samePath, topmost } from './selection';
import { BACK_WITHIN_MS, type Check } from './core.svelte';
import { EditorHistory } from './history.svelte';
import { rootSourceBox } from './sourcebox';

export { describeNode, same };
export type { Check, Hooks, Mode, Moved, Phase, Step } from './core.svelte';
export type { Measures, Refusal } from './selectionstate.svelte';

export class EditorStore extends EditorHistory {

  pointerAt = $state.raw<Point | null>(null);

  protected moveQueued = false;

  drag(paths: number[][], dx: number, dy: number): void {
    this.offset = dx === 0 && dy === 0 ? null : { paths, dx, dy };
  }

  moving(): number[][] {
    return topmost(this.selection).filter((p) => this.lockIn(p) === null);
  }

  nudge(dx: number, dy: number): void {
    if (this.others > 0) {
      void this.run(async () => {
        if (this.held(dx, dy) !== null) await this.moveNow();
      }, 'move');
      return;
    }
    const skipped = this.held(dx, dy);
    if (skipped === null) return;
    void this.commitMove().then(() => {
      if (skipped > 0) this.notice = lockedNotice(skipped, this.offset?.paths.length ?? 1);
    });
  }

  private held(dx: number, dy: number): number | null {
    const { paths, skipped, name } = this.lockReport();
    const nodes = paths.flatMap((p) => (this.root ? (nodeAt(this.root, p) ?? []) : []));
    if (this.refusedWhy()) return null;
    if (nodes.length === 0) {
      if (skipped > 0) this.notice = lockedNotice(skipped, 0, name);
      return null;
    }
    const fixed = nodes.find((n) => !movable(n));
    if (fixed) {
      this.notice = `${describeNode(fixed)} has no position to move.`;
      return null;
    }
    const offset = this.offset && this.offset.paths.length === paths.length && this.offset.paths.every((p, i) => samePath(p, paths[i])) ? this.offset : { dx: 0, dy: 0 };
    this.drag(paths, offset.dx + dx, offset.dy + dy);
    return skipped;
  }

  sourceBox(path: number[]): Box | null {
    return this.root ? rootSourceBox(this.root, path) : null;
  }

  inParent(path: number[], offset: Offset): Offset {
    const toRoot = this.measures?.toRoot(path.slice(0, -1));
    const back = toRoot ? invert(toRoot) : null;
    return back ? deltaInto(back, offset) : offset;
  }

  moveEditsOf(paths: number[][], offset: Offset): AttributeEdit[] {
    const root = this.root;
    if (!root) return [];
    return paths.flatMap((p) => {
      const node = nodeAt(root, p);
      return node ? moveEdits(node, this.inParent(p, offset)) : [];
    });
  }

  commitDrag(from: string | null): Promise<void> {
    return this.run(async () => {
      if (this.hash !== from) {
        this.notice = 'The move was not written: the mimic changed while it was dragged.';
        this.offset = null;
        return;
      }
      await this.moveNow();
    }, 'move');
  }

  commitMove(): Promise<void> {
    if (this.moveQueued) return Promise.resolve();
    this.moveQueued = true;
    return this.run(async () => {
      this.moveQueued = false;
      await this.moveNow();
    }, 'move');
  }

  private async moveNow(): Promise<void> {
    const moved = this.offset;
    const nodes = moved && this.root ? moved.paths.flatMap((p) => nodeAt(this.root as Node, p) ?? []) : [];
    if (!moved || nodes.length !== moved.paths.length || this.refusedWhy()) {
      this.offset = null;
      return;
    }
    const label = nodes.length === 1 ? `move of ${describeNode(nodes[0])}` : `move of ${nodes.length} elements`;
    const written = await this.perform(label, moved.paths[0], this.moveEditsOf(moved.paths, moved));
    const now = this.offset;
    const same = now && now.paths.length === moved.paths.length && now.paths.every((p, i) => samePath(p, moved.paths[i]));
    const left = written && same ? { dx: now.dx - moved.dx, dy: now.dy - moved.dy } : null;
    this.offset = left && (left.dx !== 0 || left.dy !== 0) ? { paths: moved.paths, ...left } : null;
  }

  protected checkKey(path: number[], tag: string): string {
    return `${this.hash} ${key(path)} ${tag}`;
  }

  checkOf(path: number[] | null, tag: string | null): Check | undefined {
    return path && tag ? this.checks.get(this.checkKey(path, tag)) : undefined;
  }

  async check(path: number[], tag: string): Promise<Check> {
    const known = this.checks.get(this.checkKey(path, tag));
    if (known && known.state !== 'checking') return known;
    if (!(await this.back())) return { state: 'unknown', message: `the server did not come back within ${BACK_WITHIN_MS / 1000} s` };
    const node = this.root ? nodeAt(this.root, path) : undefined;
    const base = this.hash;
    if (!node || base === null) return { state: 'unknown', message: 'the mimic is not open' };
    const id = this.checkKey(path, tag);
    this.checks = new Map(this.checks).set(id, { state: 'checking' });
    const answer = await checkEdits(this.name, base, [bindEdit(node, tag)]);
    const result: Check =
      answer.kind === 'accepted'
        ? { state: 'fits' }
        : answer.kind === 'refused'
          ? { state: 'refused', message: answer.message, diagnostics: answer.diagnostics }
          : { state: 'unknown', message: answer.message };
    if (this.hash === base) this.checks = new Map(this.checks).set(id, result);
    if (answer.kind === 'stale') void this.reload();
    return result;
  }

  bind(path: number[], tag: string): Promise<void> {
    return this.run(async () => {
      const node = this.root ? nodeAt(this.root, path) : undefined;
      if (!node || this.refusedWhy()) return;
      if (this.isLocked(path)) {
        this.notice = lockedNotice(1, 0);
        return;
      }
      const label = `binding of ${describeNode(node)} to ${tag}`;
      if (node.attributes['data-iron-tag'] === tag) {
        this.notice = `${describeNode(node)} is already bound to ${tag}.`;
        return;
      }
      const checked = await this.check(path, tag);
      if (checked.state === 'refused') {
        this.refuse(path, label, checked.message, checked.diagnostics);
        return;
      }
      if (checked.state === 'unknown') {
        this.notice = `The ${label} was not checked (${checked.message}); nothing was written.`;
        return;
      }
      await this.perform(label, path, [bindEdit(node, tag)]);
    });
  }

  bindSelected(tag: string): void {
    if (!this.selected) {
      this.notice = this.selection.length > 1 ? `Select one element to bind ${tag}: ${this.selection.length} are selected.` : `Select an element first, then choose ${tag} to bind it.`;
      return;
    }
    void this.bind(this.selected, tag);
  }
}
