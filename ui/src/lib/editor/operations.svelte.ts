import { BindingOps, type Catalog } from './bindingops.svelte';
import { clipboard, hold, pastedOnce, placement } from './clipboard';
import { SlotOps } from './slotops.svelte';
import { CreateOps } from './createops.svelte';
import { GeometryOps } from './geometryops.svelte';
import { IDENTITY, type Point } from './geometry';
import { descendantsOf, renameEdits, renamedIds } from './instances';
import { describeNode, drawn, nodeAt, type AttributeEdit, type Node } from './model';
import { recognise } from './recognition';
import { definitions, inheritedAt, offsetsInto, pastePlan } from './paste';
import { idsOf, indentOf, reindented, sourceAt } from './source';
import { deletePlan, duplicatePlan, groupPlan, orderPlan, ungroupPlan, type Doc, type Order, type Planned } from './structure';

export type { Preview } from './geometryops.svelte';
import type { EditorStore } from './store.svelte';
import type { ViewState } from './view.svelte';

const ID = /^[A-Za-z_][A-Za-z0-9_.-]*$/;

export class Operations extends GeometryOps {
  readonly bindings: BindingOps;
  readonly create: CreateOps;
  readonly slots: SlotOps;

  constructor(store: EditorStore, view: ViewState, catalog: Catalog = { tags: () => [], commands: () => [] }) {
    super(store, view);
    this.bindings = new BindingOps(store, view, catalog);
    this.create = new CreateOps(store, view);
    this.slots = new SlotOps(store, view, catalog);
  }

  dropped(at: Point, tag: string | null, command: string | null): Promise<boolean> {
    const { x, y, width, height } = this.view.page;
    const inside = { x: Math.min(x + width, Math.max(x, at.x)), y: Math.min(y + height, Math.max(y, at.y)) };
    const tagInfo = tag ? this.bindings.catalog.tags().find((t) => t.path === tag) : undefined;
    const known = command ? this.bindings.catalog.commands().find((c) => c.command === command) : undefined;
    if (tagInfo) return this.create.fromTag(tagInfo, inside);
    if (known) return this.create.button(known, inside);
    this.store.notice = `${tag ?? command ?? 'It'} is not in the project's ${tag ? 'tags' : 'commands'}.`;
    return Promise.resolve(false);
  }
  private structural(build: (doc: Doc) => Planned): Promise<boolean> {
    if (this.store.refusedWhy()) return Promise.resolve(false);
    return this.guarded((open) =>
      this.store.apply(() => {
        const doc = this.doc();
        return doc && open() ? build(doc) : null;
      }),
    );
  }

  remove(): Promise<boolean> {
    return this.structural((doc) => deletePlan(doc, this.targets));
  }

  duplicate(): Promise<boolean> {
    const step = this.view.nudgeStep;
    return this.structural((doc) => duplicatePlan(doc, this.targets, (p) => this.store.inParent(p, { dx: step, dy: step })));
  }

  copy(): Promise<boolean> {
    let copied = false;
    return this.store.inTurn(() => (copied = this.copyNow())).then(() => copied);
  }

  private copyNow(): boolean {
    const why = this.lockedReason();
    const doc = this.doc();
    const paths = this.targets;
    const boxes = this.boxes(paths);
    if (why || !doc || paths.length === 0 || !boxes) {
      this.store.notice = why ?? 'Select an element to copy.';
      return false;
    }
    const items = paths.map((p, i) => ({
      fragment: this.sourceText(doc, p),
      node: nodeAt(doc.root, p) as Node,
      box: boxes[i],
      parent: this.toRoot(p.slice(0, -1)) ?? IDENTITY,
      inherited: inheritedAt(doc.root, p.slice(0, -1)),
    }));
    hold({ mimic: this.store.name, items, ...definitions(doc, items.map((i) => i.fragment)) });
    void navigator.clipboard?.writeText(items.map((i) => i.fragment).join('\n')).catch(() => undefined);
    this.store.notice = `Copied ${items.length === 1 ? describeNode(items[0].node) : `${items.length} elements`}: paste with Ctrl+V here or in another mimic of this session.`;
    return true;
  }

  private sourceText(doc: Doc, path: number[]): string {
    const at = sourceAt(doc.source, path);
    return at ? reindented(doc.text, at, indentOf(doc.text, at.span.start) ?? '', '') : '';
  }

  async cut(): Promise<boolean> {
    const copied = this.copy();
    const removed = this.remove();
    return (await copied) && (await removed);
  }

  async paste(at: Point | null = this.store.pointerAt): Promise<boolean> {
    let note = '';
    let used: ReturnType<typeof clipboard> = null;
    const done = await this.store.apply(() => {
      const clip = clipboard();
      const doc = this.doc();
      if (!clip) return { refused: 'Nothing to paste: copy or cut an element first.' };
      if (!doc) return null;
      used = clip;
      const into = this.store.selection[0]?.slice(0, -1) ?? [];
      const by = placement(clip, this.store.name, this.view.nudgeStep, at);
      const planned = pastePlan(doc, clip, offsetsInto(clip.items, by, this.toRoot(into) ?? IDENTITY), into);
      note = 'note' in planned ? (planned.note ?? '') : '';
      return planned;
    });
    if (done && used) pastedOnce(used, at !== null);
    if (done && note) this.store.notice = note;
    return done;
  }

  order(how: Order): Promise<boolean> {
    return this.structural((doc) => orderPlan(doc, this.targets, how));
  }

  group(): Promise<boolean> {
    return this.structural((doc) => groupPlan(doc, this.targets));
  }

  ungroup(): Promise<boolean> {
    return this.structural((doc) => (this.targets.length === 1 ? ungroupPlan(doc, this.targets[0]) : { refused: 'Select one group to ungroup.' }));
  }

  private named1(path: number[], wanted: string, doc: Doc): { problem: string } | { edits: AttributeEdit[]; label: string } | null {
    const node = nodeAt(doc.root, path);
    if (!node) return { problem: 'The element is no longer in the file.' };
    if (this.store.isLocked(path)) return { problem: 'It is locked: unlock it in the tree (L) to name it.' };
    const id = wanted.trim();
    if (id === (node.attributes.id ?? '')) return null;
    if (id !== '' && !ID.test(id)) return { problem: 'An id starts with a letter or _ and holds only letters, digits, _, - and .' };
    const inst = id === '' ? null : recognise(node);
    const existing = idsOf(doc.text, doc.source);
    const own = new Set(inst ? [inst.id, ...descendantsOf(inst.node).flatMap((n) => n.attributes.id ?? [])] : [node.attributes.id ?? '']);
    const taken = (inst ? renamedIds(inst, id) : [id]).find((wantedId) => wantedId !== '' && existing.includes(wantedId) && !own.has(wantedId));
    if (taken !== undefined) return { problem: `#${taken} is already used by another element: an id names one element (REQ-VIS-028).` };
    if (inst) return { edits: renameEdits(inst, id), label: `naming of ${describeNode(node)} #${id} and its parts` };
    const edit: AttributeEdit = id === '' ? { op: 'remove', element: path, attribute: 'id' } : { op: 'set', element: path, attribute: 'id', value: id };
    return { edits: [edit], label: id === '' ? `removal of the id of ${describeNode(node)}` : `naming of ${describeNode(node)} #${id}` };
  }

  rename(path: number[], wanted: string): string | null {
    const doc = this.doc();
    const now = doc ? this.named1(path, wanted, doc) : { problem: 'The mimic is not open.' };
    if (!now || 'problem' in now) return now?.problem ?? null;
    void this.writeEach(() => {
      const later = this.doc();
      const checked = later ? this.named1(path, wanted, later) : null;
      if (checked && 'problem' in checked) this.store.notice = checked.problem;
      return checked && 'edits' in checked ? { label: checked.label, target: path, edits: checked.edits } : null;
    });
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
    const child = this.store.selectedNode?.children.find((c) => drawn(c) && !this.store.isHidden(c.path));
    if (child) this.store.select(child.path);
  }

  selectParent(): void {
    const path = this.store.selected;
    if (path && path.length > 1) this.store.select(path.slice(0, -1));
  }

  reveal(path: number[]): void {
    const box = this.store.measures?.box(path);
    if (box) this.view.reveal(box);
  }
}
