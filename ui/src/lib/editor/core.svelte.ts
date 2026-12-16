import { tick } from 'svelte';
import type { Connection } from '../live.svelte';
import type { DevStatus, Diagnostic } from '../types';
import { checkEdits, fileOf, readMimic, writeEdits, type Answer, type Read, type Written } from './api';
import { inverse, nodeAt, patchOf, readTree, same, sameTree, stillServes, type AttributeChange, type AttributeEdit, type Edit, type Node, type Served } from './model';
import type { Plan, Planned } from './structure';
import { replayed, undoBetween } from './textedits';
import type { Point } from './geometry';
import { Waiter } from './waiter';
import { SelectionState } from './selectionstate.svelte';

export type Mode = 'edit' | 'run';
export type Phase = 'loading' | 'ready' | 'invalid' | 'missing' | 'unavailable' | 'failed';
export type Check = { state: 'checking' } | { state: 'fits' } | { state: 'refused'; message: string; diagnostics: Diagnostic[] } | { state: 'unknown'; message: string };

export interface Step {
  label: string;
  target: number[];
  edits: Edit[];
  undo: Edit[];
  before: number[][];
  after: number[][];
  hashBefore: string;
  hashAfter: string;
}

export interface Change {
  label: string;
  target: number[];
  edits: AttributeEdit[];
}

export interface Hooks {
  restartExpected?: () => void;
}

type Sent = ({ kind: 'written' } & Written) | { kind: 'not written'; refused?: { message: string; diagnostics: Diagnostic[] } };

export interface Patched {
  changes: AttributeChange[];
}

function treeOf(text: string): Node | null {
  const document = new DOMParser().parseFromString(text, 'image/svg+xml');
  return document.querySelector('parsererror') ? null : readTree(document.documentElement);
}

export const BACK_WITHIN_MS = 10_000;

export const UNEXPECTED = (label: string, undoable = true): string =>
  `The ${label} was written, but not as the editor planned it: ${undoable ? 'its undo was built from the file as written' : 'it cannot be undone in the editor, and the steps before it still can'}; review the diff before committing.`;

export interface Moved {
  paths: number[][];
  dx: number;
  dy: number;
}

export class EditorCore extends SelectionState {
  offset = $state.raw<Moved | null>(null);
  readonly name: string;
  readonly file: string;
  text = $state('');

  opened = $state<string | null>(null);

  outsideChange = $state(false);
  outsideAt = $state<string | null>(null);

  drawing = $state('');

  patched = $state.raw<Patched | null>(null);

  hash = $state<string | null>(null);

  phase = $state<Phase>('loading');

  problem = $state('');

  invalid = $state.raw<Diagnostic[]>([]);

  mode = $state<Mode>('edit');

  link = $state<Connection>('live');

  undoStack = $state.raw<Step[]>([]);

  redoStack = $state.raw<Step[]>([]);

  writing = $state(0);

  settling = $state(false);

  banner = $state('');

  notice = $state('');

  checks = $state.raw(new Map<string, Check>());

  dragging = $state<string | null>(null);

  dropTarget = $state.raw<number[] | null>(null);

  draggingCommand = $state<string | null>(null);

  dropAt = $state.raw<Point | null>(null);

  draggingSymbol = $state.raw<string | null>(null);

  symbolAt = $state.raw<Point | null>(null);

  dropClient: Point | null = null;

  slotChoice = $state.raw<{ path: number[]; tag: string; slots: string[]; at: Point } | null>(null);

  protected chain: Promise<void> = Promise.resolve();

  protected served: Served | null = null;

  protected lost = false;

  protected readonly live = new Waiter(BACK_WITHIN_MS);

  constructor(
    name: string,
    protected readonly hooks: Hooks = {},
  ) {
    super();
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

  get busy(): boolean {
    return this.writing > 0 || this.settling || this.queued > 0;
  }

  get status(): string {
    if (this.busy) return 'Writing…';
    if (this.link === 'applying') return 'Applying…';
    return this.phase === 'ready' ? 'All changes written' : '';
  }

  setLink(link: Connection): void {
    const reconnected = link === 'live' && this.lost;
    this.link = link;
    this.lost = link !== 'live' && (this.lost || this.phase !== 'loading');
    if (link !== 'live') this.served = null;
    if (reconnected) void this.reload();
    if (link === 'live') this.live.release();
  }

  protected back(): Promise<boolean> {
    return this.live.until(this.link === 'live');
  }

  refusedWhy(): boolean {
    if (this.editable) return false;
    this.notice = this.readOnly || (this.mode === 'run' ? 'Run mode: switch to Edit (Ctrl+Enter) to change the mimic.' : `${this.file} is not open.`);
    return true;
  }

  queued = $state(0);
  protected others = 0;

  protected run(job: () => Promise<void>, kind: 'gesture' | 'move' | 'read' = 'gesture'): Promise<void> {
    if (kind !== 'read') this.queued++;
    if (kind === 'gesture') this.others++;
    const done = () => {
      if (kind !== 'read') this.queued--;
      if (kind === 'gesture') this.others--;
    };
    const next = this.chain.then(job, job).finally(done);
    this.chain = next.catch(() => undefined);
    return next;
  }

  inTurn(job: () => void): Promise<void> {
    return this.run(async () => {
      await tick();
      job();
    });
  }

  reload(): Promise<void> {
    return this.run(async () => this.adopt(await readMimic(this.name), null), 'read');
  }

  observe(dev: DevStatus): Promise<void> {
    return this.run(async () => {
      if (stillServes(dev, this.served)) return;
      this.adopt(await readMimic(this.name), null);
    }, 'read');
  }

  protected clearHistory(): void {
    this.undoStack = [];
    this.redoStack = [];
  }

  protected changedOutside(text: string): void {
    this.outsideChange = true;
    this.outsideAt = new Date().toLocaleTimeString('en-GB');
    this.opened = text;
    this.clearHistory();
  }

  protected adopt(read: Read, expected: string | null): void {
    const known = this.hash;
    if (read.kind === 'opened') {
      const { text, hash } = read.mimic;
      if (known !== null && hash !== known && hash !== expected) {
        this.banner = `${this.file} changed outside the editor: it was reloaded, and the undo stack is cleared.`;
        this.changedOutside(text);
      }
      this.opened ??= text;
      if (hash !== known) {
        const document = new DOMParser().parseFromString(text, 'image/svg+xml');
        this.root = readTree(document.documentElement);
        this.text = text;
        this.drawing = text;
        this.patched = null;
        this.hash = hash;
        this.checks = new Map();
      }
      const root = this.root;
      if (root && this.selection.some((p) => !nodeAt(root, p))) this.selection = this.selection.filter((p) => nodeAt(root, p));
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

  protected async readAgain(): Promise<Read> {
    const read = await readMimic(this.name);
    if (read.kind !== 'failed' || !(await this.back())) return read;
    return readMimic(this.name);
  }

  protected async send(label: string, target: number[], edits: Edit[], field?: string): Promise<Sent> {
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
      this.refuse(target, label, answer.message, answer.diagnostics, field);
      return { kind: 'not written', refused: { message: answer.message, diagnostics: answer.diagnostics } };
    }
    this.adopt(await this.readAgain(), null);
    if (answer.kind === 'stale') {
      this.banner = `${this.file} changed outside the editor: the ${label} was not written; the file was reloaded, and the undo stack is cleared.`;
      this.changedOutside(this.text);
    } else {
      this.notice = `The ${label} may not have been written: ${answer.message}. The file was read again.`;
    }
    return { kind: 'not written' };
  }

  protected async settle(sent: Sent, edits: Edit[]): Promise<void> {
    try {
      await this.settleWritten(sent, edits);
    } finally {
      this.settling = false;
    }
  }

  protected async settleWritten(sent: Sent, edits: Edit[]): Promise<void> {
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

  protected async perform(label: string, target: number[], edits: AttributeEdit[]): Promise<boolean> {
    const root = this.root;
    if (!root || edits.length === 0) return false;
    return this.write({ label, edits, undo: inverse(root, edits), select: this.selection }, target);
  }

  protected async write(plan: Plan, target: number[], field?: string): Promise<boolean> {
    const hashBefore = this.hash;
    if (hashBefore === null || plan.edits.length === 0) return false;
    const before = this.selection;
    const text = this.text;
    const expect = plan.expect ?? replayed(text, plan.edits);
    const sent = await this.send(plan.label, target, plan.edits, field);
    if (sent.kind === 'written') {
      const undo = sent.text === expect ? plan.undo : undoBetween(text, sent.text);
      if (undo) this.undoStack = [...this.undoStack, { label: plan.label, target, edits: plan.edits, undo, before, after: plan.select, hashBefore, hashAfter: sent.hash }];
      this.redoStack = [];
      this.remember(plan.edits);
      if (sent.text !== expect) this.notice = UNEXPECTED(plan.label, undo !== null);
    }
    await this.settle(sent, plan.edits);
    if (sent.kind === 'written') this.selection = plan.select.filter((p) => this.root && nodeAt(this.root, p));
    return sent.kind === 'written';
  }

  apply(build: () => Planned | null, checked: { target: number[]; field?: string } | null = null): Promise<boolean> {
    let written = false;
    return this.run(async () => {
      await tick();
      if (this.refusedWhy()) return;
      const planned = build();
      if (!planned) return;
      if ('refused' in planned) {
        this.notice = planned.refused;
        return;
      }
      const target = checked?.target ?? planned.select[0] ?? this.selection[0] ?? [];
      if (checked && !(await this.dryRun(planned, target, checked.field))) return;
      written = await this.write(planned, target, checked?.field);
    }).then(() => written);
  }

  private async dryRun(plan: Plan, target: number[], field: string | undefined): Promise<boolean> {
    const base = this.hash;
    if (!(await this.back()) || base === null || base !== this.hash) {
      this.notice = `The ${plan.label} was not checked: the server did not come back, or ${this.file} changed; nothing was written.`;
      return false;
    }
    const answer = await checkEdits(this.name, base, plan.edits);
    if (answer.kind === 'accepted') return true;
    if (answer.kind === 'refused') this.refuse(target, plan.label, answer.message, answer.diagnostics, field);
    else if (answer.kind === 'stale') this.adopt(await this.readAgain(), null);
    else this.notice = `The ${plan.label} was not checked (${answer.message}); nothing was written.`;
    return false;
  }

  refuse(target: number[], label: string, message: string, diagnostics: Diagnostic[], field?: string): void {
    this.refusals = [...this.refusals.filter((r) => !same(r.target, target)), { target, label, message, diagnostics, marked: true, field }];
  }

  setMode(mode: Mode): void {
    this.mode = mode;
    this.dropTarget = null;
    this.dropAt = null;
  }

  confirmSaved(): void {
    this.notice =
      this.busy || this.link === 'applying'
        ? 'Still writing: every change is in the file once its answer arrives.'
        : `Every change is already written to ${this.file}; there is nothing to save.`;
  }

  writeAttributes(build: () => Change | null): Promise<boolean> {
    let written = false;
    return this.run(async () => {
      await tick();
      if (this.refusedWhy()) return;
      const change = build();
      if (!change || change.edits.length === 0) return;
      written = await this.perform(change.label, change.target, change.edits);
    }).then(() => written);
  }
}
