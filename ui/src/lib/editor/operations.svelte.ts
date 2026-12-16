import { alignOffsets, distributeOffsets, referenceOf, type Axis, type Edge } from './arrange';
import { clipboard, hold, pasted, pastedOnce, placement } from './clipboard';
import { boxThrough, IDENTITY, invert, through, union, type Box, type Matrix, type Offset, type Point } from './geometry';
import { addressOf, describeNode, drawn, moveEdits, nodeAt, type AttributeEdit, type Node } from './model';
import type { Grip } from './pointer';
import { cannotResize, forcedProportional, lineEndEdits, lineEnds, ownBox, resizedBox, scaleEdits } from './resize';
import { topmost } from './selection';
import { idsOf } from './source';
import type { EditorStore } from './store.svelte';
import { deletePlan, docOf, duplicatePlan, groupPlan, orderPlan, pastePlan, ungroupPlan, type Doc, type Order, type Planned } from './structure';
import type { ViewState } from './view.svelte';

export interface Preview {
  paths: number[][];
  edits: AttributeEdit[];
  box: Box;
  label: string;
  hash: string | null;
}

const ID = /^[A-Za-z_][A-Za-z0-9_.-]*$/;

export class Operations {
  preview = $state.raw<Preview | null>(null);

  constructor(
    readonly store: EditorStore,
    readonly view: ViewState,
  ) {}

  private get targets(): number[][] {
    return topmost(this.store.selection);
  }

  private nodes(paths: number[][] = this.targets): Node[] {
    const root = this.store.root;
    return root ? paths.flatMap((p) => nodeAt(root, p) ?? []) : [];
  }

  private toRoot(path: number[]): Matrix | null {
    return this.store.measures?.toRoot(path) ?? null;
  }

  private boxes(paths: number[][]): Box[] | null {
    const boxes = paths.map((p) => this.store.measures?.box(p));
    return boxes.every((b): b is Box => b !== undefined) ? boxes : null;
  }

  private doc() {
    const root = this.store.root;
    return root ? docOf(root, this.store.text) : null;
  }

  private structural(build: (doc: Doc) => Planned): Promise<boolean> {
    if (this.store.refusedWhy()) return Promise.resolve(false);
    return this.store.apply(() => {
      const doc = this.doc();
      return doc ? build(doc) : null;
    });
  }

  remove(): Promise<boolean> {
    return this.structural((doc) => deletePlan(doc, this.targets));
  }

  duplicate(): Promise<boolean> {
    const step = this.view.nudgeStep;
    return this.structural((doc) => duplicatePlan(doc, this.targets, (p) => this.store.inParent(p, { dx: step, dy: step })));
  }

  copy(): boolean {
    const doc = this.doc();
    const paths = this.targets;
    const boxes = this.boxes(paths);
    if (!doc || paths.length === 0 || !boxes) {
      this.store.notice = 'Select an element to copy.';
      return false;
    }
    const items = paths.map((p, i) => ({ fragment: this.sourceText(p) ?? '', node: nodeAt(doc.root, p) as Node, box: boxes[i], parent: this.toRoot(p.slice(0, -1)) ?? IDENTITY }));
    hold({ mimic: this.store.name, items });
    void navigator.clipboard?.writeText(items.map((i) => i.fragment).join('\n')).catch(() => undefined);
    this.store.notice = `Copied ${items.length === 1 ? describeNode(items[0].node) : `${items.length} elements`}: paste with Ctrl+V here or in another mimic of this session.`;
    return true;
  }

  private sourceText(path: number[]): string | null {
    const doc = this.doc();
    let at = doc?.source;
    for (const i of path) at = at?.children[i];
    return at && doc ? doc.text.slice(at.span.start, at.span.end) : null;
  }

  async cut(): Promise<boolean> {
    return this.copy() && (await this.remove());
  }

  async paste(at: Point | null = this.store.pointerAt): Promise<boolean> {
    const clip = clipboard();
    if (!clip) {
      this.store.notice = 'Nothing to paste: copy or cut an element first.';
      return false;
    }
    const by = placement(clip, this.store.name, this.view.nudgeStep, at);
    const done = await this.structural((doc) => pastePlan(doc, pasted(clip, by)));
    if (done) pastedOnce(clip, at !== null);
    return done;
  }

  order(how: Order): Promise<boolean> {
    return this.structural((doc) => orderPlan(doc, this.targets, how));
  }

  group(): Promise<boolean> {
    return this.structural((doc) => groupPlan(doc, this.targets));
  }

  ungroup(): Promise<boolean> {
    const targets = this.targets;
    if (targets.length !== 1) {
      this.store.notice = 'Select one group to ungroup.';
      return Promise.resolve(false);
    }
    return this.structural((doc) => ungroupPlan(doc, targets[0]));
  }

  private shiftEach(label: string, offsetsOf: (paths: number[][]) => Offset[] | null): void {
    if (this.store.refusedWhy()) return;
    void this.store.writeAttributes(() => {
      const root = this.store.root;
      const paths = this.targets;
      const offsets = offsetsOf(paths);
      if (!root || !offsets || paths.length === 0) return null;
      const edits = paths.flatMap((p, i) => {
        const node = nodeAt(root, p);
        return node ? moveEdits(node, this.store.inParent(p, offsets[i])) : [];
      });
      if (edits.length === 0) this.store.notice = `Nothing moved: the ${label} is already so.`;
      return { label: `${label} of ${this.named(paths)}`, target: paths[0], edits };
    });
  }

  private named(paths: number[][]): string {
    return paths.length === 1 ? describeNode(this.nodes(paths)[0]) : `${paths.length} elements`;
  }

  reference(): string {
    return this.targets.length > 1 ? 'to selection' : 'to page';
  }

  align(edge: Edge): void {
    this.shiftEach(`alignment ${edge} to the ${this.targets.length > 1 ? 'selection' : 'page'}`, (paths) => {
      const boxes = this.boxes(paths);
      return boxes ? alignOffsets(boxes, edge, referenceOf(boxes, this.view.page).box) : null;
    });
  }

  distribute(axis: Axis): void {
    this.shiftEach(`distribution ${axis === 'x' ? 'across' : 'down'}`, (paths) => {
      const boxes = this.boxes(paths);
      return boxes && paths.length >= 3 ? distributeOffsets(boxes, axis) : null;
    });
  }

  whyNoResize(): string | null {
    const nodes = this.nodes();
    if (nodes.length === 0) return 'Select an element to resize.';
    for (const node of nodes) {
      const why = cannotResize(node, this.toRoot(node.path));
      if (why) return nodes.length === 1 ? why : `${describeNode(node)}: ${why}`;
    }
    return null;
  }

  frame(): Box | null {
    const nodes = this.nodes();
    if (this.whyNoResize()) return null;
    const boxes = nodes.map((n) => {
      const own = ownBox(n);
      const m = this.toRoot(n.path);
      return own && m ? boxThrough(m, own) : null;
    });
    return boxes.every((b): b is Box => b !== null) ? union(boxes) : null;
  }

  resizeStart(): Box | null {
    return this.frame();
  }

  resizeTo(grip: Grip, from: Box | null, point: Point, proportional: boolean, fromCentre: boolean): void {
    const nodes = this.nodes();
    if (!from || nodes.length === 0) return;
    if (grip.kind === 'end') {
      const node = nodes[0];
      const m = this.toRoot(node.path);
      const back = m ? invert(m) : null;
      const ends = lineEnds(node);
      if (!m || !back || !ends) return;
      const other = through(m, ends[grip.end === 1 ? 1 : 0]);
      const at = proportional ? angled(other, point) : point;
      const local = through(back, at);
      const edits = lineEndEdits(node, grip.end, local);
      const box = { x: Math.min(other.x, at.x), y: Math.min(other.y, at.y), width: Math.abs(at.x - other.x), height: Math.abs(at.y - other.y) };
      this.preview = { paths: [node.path], edits, box, label: `resize of ${describeNode(node)}`, hash: this.store.hash };
      return;
    }
    const to = resizedBox(from, grip.handle, point, { proportional: proportional || forcedProportional(nodes), fromCentre, min: 1 });
    const edits = nodes.flatMap((n) => {
      const m = this.toRoot(n.path);
      return m ? scaleEdits(n, m, from, to) : [];
    });
    this.preview = { paths: nodes.map((n) => n.path), edits, box: to, label: `resize of ${this.named(nodes.map((n) => n.path))}`, hash: this.store.hash };
  }

  resizeEnd(commit: boolean): void {
    const preview = this.preview;
    if (!commit || !preview || preview.edits.length === 0) {
      this.preview = null;
      return;
    }
    void this.store
      .writeAttributes(() => {
        if (this.store.hash !== preview.hash) {
          this.store.notice = `The ${preview.label} was not written: the mimic changed while it was dragged.`;
          return null;
        }
        return { label: preview.label, target: preview.paths[0], edits: preview.edits };
      })
      .finally(() => {
        if (this.preview === preview) this.preview = null;
      });
  }

  resizeByKey(dx: number, dy: number): void {
    const why = this.whyNoResize();
    const from = this.frame();
    if (why || !from) {
      this.store.notice = why ?? 'Nothing to resize.';
      return;
    }
    const handle = dx !== 0 ? 'e' : 's';
    this.resizeTo({ kind: 'box', handle }, from, { x: from.x + from.width + dx, y: from.y + from.height + dy }, false, false);
    this.resizeEnd(true);
  }

  rename(path: number[], wanted: string): string | null {
    const node = this.store.root ? nodeAt(this.store.root, path) : undefined;
    const doc = this.doc();
    if (!node || !doc) return 'The element is no longer in the file.';
    const id = wanted.trim();
    if (id === (node.attributes.id ?? '')) return null;
    if (id !== '' && !ID.test(id)) return 'An id starts with a letter or _ and holds only letters, digits, _, - and .';
    if (id !== '' && idsOf(doc.text, doc.source).includes(id)) return `#${id} is already used by another element: an id names one element (REQ-VIS-028).`;
    const edit: AttributeEdit = id === '' ? { op: 'remove', element: path, attribute: 'id' } : { op: 'set', element: path, attribute: 'id', value: id };
    const label = id === '' ? `removal of the id of ${describeNode(node)}` : `naming of ${describeNode(node)} #${id}`;
    const hash = this.store.hash;
    void this.store.writeAttributes(() => (this.store.hash === hash ? { label, target: path, edits: [edit] } : null));
    return null;
  }

  selectAll(): void {
    const root = this.store.root;
    if (!root) return;
    const parents = [...new Set(this.store.selection.map((p) => p.slice(0, -1).join('/')))];
    const scope = parents.length === 1 && parents[0] !== '' ? parents[0].split('/').map(Number) : [];
    const parent = nodeAt(root, scope) ?? root;
    this.store.selectMany(parent.children.filter((c) => drawn(c) && !this.store.isHidden(c.path) && !this.store.isLocked(c.path)).map((c) => c.path));
  }

  enterGroup(): void {
    const node = this.store.selectedNode;
    const child = node?.children.find((c) => drawn(c) && !this.store.isHidden(c.path));
    if (child) this.store.select(child.path);
  }

  selectParent(): void {
    const path = this.store.selected;
    if (path && path.length > 1) this.store.select(path.slice(0, -1));
  }

  fieldEdits(name: string, value: number): AttributeEdit[] {
    return this.nodes().flatMap((n) => {
      const text = String(Math.round(value * 1000) / 1000);
      return n.attributes[name] === text ? [] : [{ op: 'set' as const, element: addressOf(n), attribute: name, value: text }];
    });
  }

  setField(name: string, value: number): void {
    void this.store.writeAttributes(() => {
      const nodes = this.nodes();
      return nodes.length > 0 ? { label: `${name} of ${this.named(nodes.map((n) => n.path))}`, target: nodes[0].path, edits: this.fieldEdits(name, value) } : null;
    });
  }

  moveBoxTo(axis: 'x' | 'y', value: number): void {
    this.shiftEach('move', (paths) => {
      const box = union(this.boxes(paths) ?? []);
      if (!box) return null;
      const by = value - (axis === 'x' ? box.x : box.y);
      return paths.map(() => (axis === 'x' ? { dx: by, dy: 0 } : { dx: 0, dy: by }));
    });
  }

  reveal(path: number[]): void {
    const box = this.store.measures?.box(path);
    if (box) this.view.reveal(box);
  }
}

function angled(from: Point, to: Point): Point {
  const dx = to.x - from.x;
  const dy = to.y - from.y;
  const length = Math.hypot(dx, dy);
  const angle = Math.round(Math.atan2(dy, dx) / (Math.PI / 4)) * (Math.PI / 4);
  return { x: from.x + Math.round(Math.cos(angle) * length * 1000) / 1000, y: from.y + Math.round(Math.sin(angle) * length * 1000) / 1000 };
}
