import type { Diagnostic } from '../types';
import type { Box, Matrix } from './geometry';
import { describeNode, isAttributeEdit, isLocalEdit, key, nodeAt, type Edit, type Node } from './model';
import { samePath, topmost, unlocked } from './selection';
import { afterAdd, afterRemove } from './structure';

function toggledKey(set: Set<string>, k: string): Set<string> {
  const next = new Set(set);
  if (next.has(k)) next.delete(k);
  else next.add(k);
  return next;
}

export interface Measures {
  box(path: number[]): Box | undefined;
  toRoot(path: number[]): Matrix | null;
  page(): Box;
}

export interface Refusal {
  target: number[];
  label: string;
  message: string;
  diagnostics: Diagnostic[];
  marked: boolean;
  field?: string;
}

export class SelectionState {
  root = $state.raw<Node | null>(null);

  selection = $state.raw<number[][]>([]);

  hidden = $state.raw(new Set<string>());

  locked = $state.raw(new Set<string>());

  measures = $state.raw<Measures | null>(null);

  refusals = $state.raw<Refusal[]>([]);

  get selected(): number[] | null {
    return this.selection.length === 1 ? this.selection[0] : null;
  }

  get selectedNode(): Node | null {
    return this.root && this.selected ? (nodeAt(this.root, this.selected) ?? null) : null;
  }

  get selectedNodes(): Node[] {
    const root = this.root;
    return root ? this.selection.flatMap((p) => nodeAt(root, p) ?? []) : [];
  }

  isSelected(path: number[]): boolean {
    return this.selection.some((s) => samePath(s, path));
  }

  protected remember(edits: Edit[]): void {
    if (edits.every(isLocalEdit)) return;
    const remap = (set: Set<string>) => {
      let paths = [...set].map((k) => (k === '' ? [] : k.split('/').map(Number)));
      for (const edit of edits) {
        if (edit.op === 'add') paths = paths.map((p) => afterAdd(p, edit.parent as number[], edit.index));
        else if (!isLocalEdit(edit)) paths = paths.flatMap((p) => { const left = afterRemove(p, edit.element as number[]); return left ? [left] : []; });
      }
      return new Set(paths.map(key));
    };
    this.hidden = remap(this.hidden);
    this.locked = remap(this.locked);
  }

  select(path: number[] | null): void {
    this.selection = path ? [path] : [];
  }

  selectMany(paths: number[][]): void {
    this.selection = paths;
  }

  deselect(): void {
    this.selection = [];
    this.refusals = this.refusals.map((r) => ({ ...r, marked: false }));
  }

  toggleHidden(path: number[]): void {
    this.hidden = toggledKey(this.hidden, key(path));
    if (this.hidden.has(key(path))) this.selection = this.selection.filter((p) => !samePath(p, path));
  }

  toggleLocked(path: number[]): void {
    this.locked = toggledKey(this.locked, key(path));
  }

  lockIn(path: number[]): number[] | null {
    for (let n = 1; n <= path.length; n++) if (this.locked.has(key(path.slice(0, n)))) return path.slice(0, n);
    const below = [...this.locked].find((k) => path.length === 0 || k.startsWith(`${key(path)}/`));
    return below === undefined ? null : below.split('/').map(Number);
  }

  lockReport(): { paths: number[][]; skipped: number; name: string } {
    const { paths, skipped } = unlocked(this.selection, (p) => this.lockIn(p) !== null);
    const first = topmost(this.selection).map((p) => this.lockIn(p)).find((p): p is number[] => p !== null);
    const node = first && this.root ? nodeAt(this.root, first) : undefined;
    return { paths, skipped, name: node ? describeNode(node) : '' };
  }

  isLocked(path: number[]): boolean {
    return this.blockedBy(this.locked, path);
  }

  isHidden(path: number[]): boolean {
    return this.blockedBy(this.hidden, path);
  }

  protected blockedBy(set: Set<string>, path: number[]): boolean {
    if (set.size === 0) return false;
    for (let n = 1; n <= path.length; n++) if (set.has(key(path.slice(0, n)))) return true;
    return false;
  }
}
