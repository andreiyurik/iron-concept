import type { Connection } from '../live.svelte';
import type { DevStatus, Diagnostic } from '../types';
import { checkEdits, fileOf, readMimic, writeEdits, type Answer, type Read, type Written } from './api';
import { bindEdit, describeNode, inverse, key, moveEdits, movable, nodeAt, patchOf, readTree, same, sameTree, stillServes, type AttributeChange, type Edit, type Node, type Served } from './model';
import { Waiter } from './waiter';

export type Mode = 'edit' | 'run';
export type Phase = 'loading' | 'ready' | 'invalid' | 'missing' | 'unavailable' | 'failed';
export type Check = { state: 'checking' } | { state: 'fits' } | { state: 'refused'; message: string; diagnostics: Diagnostic[] } | { state: 'unknown'; message: string };

export interface Step {
  label: string;
  target: number[];
  edits: Edit[];
  undo: Edit[];
}

export interface Refusal {
  target: number[];
  label: string;
  message: string;
  diagnostics: Diagnostic[];
  marked: boolean;
}

export interface Moved {
  path: number[];
  dx: number;
  dy: number;
}

export interface Hooks {
  restartExpected?: () => void;
}

type Sent = ({ kind: 'written' } & Written) | { kind: 'not written' };

export interface Patched {
  changes: AttributeChange[];
}

function treeOf(text: string): Node | null {
  const document = new DOMParser().parseFromString(text, 'image/svg+xml');
  return document.querySelector('parsererror') ? null : readTree(document.documentElement);
}

export const BACK_WITHIN_MS = 10_000;

export { describeNode, same };

export class EditorStore {
  readonly name: string;
  readonly file: string;
  text = $state('');
  drawing = $state('');
  patched = $state.raw<Patched | null>(null);
  hash = $state<string | null>(null);
  root = $state.raw<Node | null>(null);
  phase = $state<Phase>('loading');
  problem = $state('');
  invalid = $state.raw<Diagnostic[]>([]);
  mode = $state<Mode>('edit');
  link = $state<Connection>('live');
  selected = $state.raw<number[] | null>(null);
  offset = $state.raw<Moved | null>(null);
  undoStack = $state.raw<Step[]>([]);
  redoStack = $state.raw<Step[]>([]);
  writing = $state(0);
  settling = $state(false);
  refusals = $state.raw<Refusal[]>([]);
  banner = $state('');
  notice = $state('');
  checks = $state.raw(new Map<string, Check>());
  dragging = $state<string | null>(null);
  dropTarget = $state.raw<number[] | null>(null);

  private chain: Promise<void> = Promise.resolve();
  private moveQueued = false;
  private served: Served | null = null;
  private lost = false;
  private readonly live = new Waiter(BACK_WITHIN_MS);

  constructor(
    name: string,
    private readonly hooks: Hooks = {},
  ) {
    this.name = name;
    this.file = fileOf(name);
  }

  get readOnly(): string {
    if (this.phase === 'invalid') return `${this.file} does not validate: fix it in text, and the editor reopens it.`;
    if (this.link !== 'live' && this.link !== 'applying') return 'Not connected: nothing can be written.';
    return '';
  }

  get editable(): boolean {
    return this.phase === 'ready' && this.mode === 'edit' && !this.readOnly;
  }

  get selectedNode(): Node | null {
    return this.root && this.selected ? (nodeAt(this.root, this.selected) ?? null) : null;
  }

  get busy(): boolean {
    return this.writing > 0 || this.settling;
  }

  get status(): string {
    if (this.busy) return 'writing…';
    if (this.link === 'applying') return 'applying…';
    return this.phase === 'ready' ? 'every change written' : '';
  }

  setLink(link: Connection): void {
    const reconnected = link === 'live' && this.lost;
    this.link = link;
    this.lost = link !== 'live' && (this.lost || this.phase !== 'loading');
    if (link !== 'live') this.served = null;
    if (reconnected) void this.reload();
    if (link === 'live') this.live.release();
  }

  private back(): Promise<boolean> {
    return this.live.until(this.link === 'live');
  }

  private refusedWhy(): boolean {
    if (this.editable) return false;
    this.notice = this.readOnly || (this.mode === 'run' ? 'Run mode: switch to Edit (Ctrl+Enter) to change the mimic.' : `${this.file} is not open.`);
    return true;
  }

  private run(job: () => Promise<void>): Promise<void> {
    const next = this.chain.then(job, job);
    this.chain = next.catch(() => undefined);
    return next;
  }

  reload(): Promise<void> {
    return this.run(async () => this.adopt(await readMimic(this.name), null));
  }

  observe(dev: DevStatus): Promise<void> {
    return this.run(async () => {
      if (stillServes(dev, this.served)) return;
      this.adopt(await readMimic(this.name), null);
    });
  }

  private clearHistory(): void {
    this.undoStack = [];
    this.redoStack = [];
  }

  private adopt(read: Read, expected: string | null): void {
    const known = this.hash;
    if (read.kind === 'opened') {
      const { text, hash } = read.mimic;
      if (known !== null && hash !== known && hash !== expected) {
        this.banner = `${this.file} changed outside the editor: it was reloaded, and the undo stack is cleared.`;
        this.clearHistory();
      }
      if (hash !== known) {
        const document = new DOMParser().parseFromString(text, 'image/svg+xml');
        this.root = readTree(document.documentElement);
        this.text = text;
        this.drawing = text;
        this.patched = null;
        this.hash = hash;
        this.checks = new Map();
      }
      if (this.selected && !this.selectedNode) this.selected = null;
      this.phase = 'ready';
      this.invalid = [];
      this.problem = '';
      return;
    }
    if (read.kind === 'invalid') {
      if (this.phase !== 'invalid') this.clearHistory();
      this.phase = 'invalid';
      this.invalid = read.diagnostics;
      this.problem = read.message;
      this.hash = null;
      this.offset = null;
      return;
    }
    if (read.kind !== 'failed' || this.phase === 'loading') {
      this.phase = read.kind;
      this.problem = read.message;
      return;
    }
    this.notice = `Cannot read ${this.file} again (${read.message}).`;
  }

  private async readAgain(): Promise<Read> {
    const read = await readMimic(this.name);
    if (read.kind !== 'failed' || !(await this.back())) return read;
    return readMimic(this.name);
  }

  private async send(label: string, target: number[], edits: Edit[]): Promise<Sent> {
    const base = this.hash;
    if (!(await this.back())) {
      this.notice = `The ${label} was not written: the server did not come back within ${BACK_WITHIN_MS / 1000} s of the last change.`;
      return { kind: 'not written' };
    }
    if (base === null || base !== this.hash) {
      this.notice = `The ${label} was not written: ${this.file} changed while it waited.`;
      return { kind: 'not written' };
    }
    this.writing++;
    let answer: Answer<Written>;
    try {
      answer = await writeEdits(this.name, base, edits);
    } finally {
      this.settling = true;
      this.writing--;
    }
    if (answer.kind === 'accepted') {
      if (answer.applied === 'restarting') this.hooks.restartExpected?.();
      this.served = answer.served;
      this.refusals = this.refusals.filter((r) => !same(r.target, target));
      this.notice = '';
      return { kind: 'written', hash: answer.hash, text: answer.text, applied: answer.applied, served: answer.served };
    }
    if (answer.kind === 'refused') {
      this.refuse(target, label, answer.message, answer.diagnostics);
      return { kind: 'not written' };
    }
    this.adopt(await this.readAgain(), null);
    if (answer.kind === 'stale') {
      this.banner = `${this.file} changed outside the editor: the ${label} was not written; the file was reloaded, and the undo stack is cleared.`;
      this.clearHistory();
    } else {
      this.notice = `The ${label} may not have been written: ${answer.message}. The file was read again.`;
    }
    return { kind: 'not written' };
  }

  private async settle(sent: Sent, edits: Edit[]): Promise<void> {
    try {
      await this.settleWritten(sent, edits);
    } finally {
      this.settling = false;
    }
  }

  private async settleWritten(sent: Sent, edits: Edit[]): Promise<void> {
    if (sent.kind !== 'written') return;
    if (sent.applied === 'superseded') {
      this.adopt(await this.readAgain(), sent.hash);
      return;
    }
    const patch = this.root ? patchOf(this.root, edits) : null;
    const parsed = patch ? treeOf(sent.text) : null;
    if (!patch || !parsed || !sameTree(patch.tree, parsed)) {
      this.adopt({ kind: 'opened', mimic: { name: this.name, text: sent.text, hash: sent.hash } }, sent.hash);
      return;
    }
    this.root = patch.tree;
    this.text = sent.text;
    this.hash = sent.hash;
    this.checks = new Map();
    this.patched = { changes: patch.changes };
  }

  private async perform(label: string, target: number[], edits: Edit[]): Promise<boolean> {
    const root = this.root;
    if (!root || edits.length === 0) return false;
    const undo = inverse(root, edits);
    const sent = await this.send(label, target, edits);
    if (sent.kind === 'written') {
      this.undoStack = [...this.undoStack, { label, target, edits, undo }];
      this.redoStack = [];
    }
    await this.settle(sent, edits);
    return sent.kind === 'written';
  }

  refuse(target: number[], label: string, message: string, diagnostics: Diagnostic[]): void {
    this.refusals = [...this.refusals.filter((r) => !same(r.target, target)), { target, label, message, diagnostics, marked: true }];
  }

  select(path: number[] | null): void {
    this.selected = path;
  }

  deselect(): void {
    this.selected = null;
    this.refusals = this.refusals.map((r) => ({ ...r, marked: false }));
  }

  setMode(mode: Mode): void {
    this.mode = mode;
    this.dropTarget = null;
  }

  confirmSaved(): void {
    this.notice =
      this.busy || this.link === 'applying'
        ? 'Still writing: every change is in the file once its answer arrives.'
        : `Every change is already written to ${this.file}; there is nothing to save.`;
  }

  private replay(direction: 'undo' | 'redo'): Promise<void> {
    return this.run(async () => {
      const [from, to] = direction === 'undo' ? (['undoStack', 'redoStack'] as const) : (['redoStack', 'undoStack'] as const);
      const step = this[from].at(-1);
      if (!step || this.refusedWhy()) return;
      const sent = await this.send(`${direction} of the ${step.label}`, step.target, direction === 'undo' ? step.undo : step.edits);
      if (sent.kind === 'written') {
        this[from] = this[from].slice(0, -1);
        this[to] = [...this[to], step];
      }
      await this.settle(sent, direction === 'undo' ? step.undo : step.edits);
    });
  }

  undo(): Promise<void> {
    return this.replay('undo');
  }

  redo(): Promise<void> {
    return this.replay('redo');
  }

  drag(path: number[], dx: number, dy: number): void {
    this.offset = dx === 0 && dy === 0 ? null : { path, dx, dy };
  }

  nudge(dx: number, dy: number): void {
    const node = this.selectedNode;
    if (!node || this.refusedWhy()) return;
    if (!movable(node)) {
      this.notice = `${describeNode(node)} has no position to move.`;
      return;
    }
    const base = this.offset && same(this.offset.path, node.path) ? this.offset : { dx: 0, dy: 0 };
    this.drag(node.path, base.dx + dx, base.dy + dy);
    void this.commitMove();
  }

  commitMove(): Promise<void> {
    if (this.moveQueued) return Promise.resolve();
    this.moveQueued = true;
    return this.run(async () => {
      this.moveQueued = false;
      const moved = this.offset;
      const node = moved && this.root ? nodeAt(this.root, moved.path) : undefined;
      if (!moved || !node || this.refusedWhy()) {
        this.offset = null;
        return;
      }
      const written = await this.perform(`move of ${describeNode(node)}`, moved.path, moveEdits(node, moved));
      const now = this.offset;
      const left = written && now && same(now.path, moved.path) ? { dx: now.dx - moved.dx, dy: now.dy - moved.dy } : null;
      this.offset = left && (left.dx !== 0 || left.dy !== 0) ? { path: moved.path, ...left } : null;
    });
  }

  private checkKey(path: number[], tag: string): string {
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
      this.notice = `Select an element first, then choose ${tag} to bind it.`;
      return;
    }
    void this.bind(this.selected, tag);
  }
}
