import { sourceOf } from '../symbols/library';
import { defaultCommandValue } from './bindings';
import { exactPlan } from './exactplan';
import { compatible, resizedTransform, slotEdits, type Instance } from './instances';
import { recognise } from './recognition';
import { nodeAt } from './model';
import { OpsBase } from './opsbase.svelte';
import { lockedNotice } from './selection';
import { indentOf, indentUnit, sourceAt } from './source';
import type { Catalog } from './bindingops.svelte';
import type { EditorStore } from './store.svelte';
import type { ViewState } from './view.svelte';

export class SlotOps extends OpsBase {
  constructor(
    store: EditorStore,
    view: ViewState,
    private readonly catalog: Catalog,
  ) {
    super(store, view);
  }

  bind(path: number[], slotName: string, reference: string): Promise<boolean> {
    if (this.store.refusedWhy()) return Promise.resolve(false);
    return this.store.apply(
      () => {
        const doc = this.doc();
        const node = doc ? nodeAt(doc.root, path) : undefined;
        const inst = node ? recognise(node) : null;
        const state = inst?.slots.find((s) => s.slot.name === slotName);
        if (!doc || !inst || !state) return null;
        if (this.store.lockIn(path) !== null) return { refused: lockedNotice(1, 0) };
        const command = state.slot.kind === 'command' ? this.catalog.commands().find((c) => c.command === reference) : undefined;
        if (state.slot.kind === 'command' && !command) return { refused: `No command named ${reference}.` };
        const at = sourceAt(doc.source, path);
        const inner = at ? (indentOf(doc.text, at.span.start) ?? '') + indentUnit(doc.text, doc.source) : '  ';
        const edits = slotEdits(inst, slotName, sourceOf(inst.spec), reference, command ? defaultCommandValue(command) : null, inner);
        if (edits.length === 0) {
          this.store.notice = `${state.slot.label} of ${inst.id} is already bound to ${reference}.`;
          return null;
        }
        return exactPlan(doc, `binding of ${state.slot.label} of ${inst.id} to ${reference}`, edits, this.store.selection);
      },
      { target: path, field: `slot:${slotName}` },
    );
  }

  private around(path: number[]): Instance | null {
    const root = this.store.root;
    for (let n = path.length; n > 0 && root; n--) {
      const node = nodeAt(root, path.slice(0, n));
      const inst = node ? recognise(node) : null;
      if (inst) return inst;
    }
    return null;
  }

  async dropTag(path: number[], tag: string): Promise<void> {
    const inst = this.around(path);
    if (!inst) return this.store.bind(path, tag);
    const info = this.catalog.tags().find((t) => t.path === tag);
    const fits = inst.slots.filter((s) => info && compatible(s.slot, info)).map((s) => s.slot.name);
    this.store.select(inst.node.path);
    if (fits.length === 0) this.store.notice = `${inst.id} has no slot that takes ${tag}${info ? ` (${info.type})` : ''}.`;
    else if (fits.length === 1) await this.bind(inst.node.path, fits[0], tag);
    else this.store.slotChoice = { path: inst.node.path, tag, slots: fits, at: this.store.dropClient ?? { x: 0, y: 0 } };
  }

  resize(path: number[], percent: number): Promise<boolean> {
    if (this.store.refusedWhy()) return Promise.resolve(false);
    return this.store.apply(() => {
      const doc = this.doc();
      const node = doc ? nodeAt(doc.root, path) : undefined;
      const inst = node ? recognise(node) : null;
      const transform = inst ? resizedTransform(inst, percent) : null;
      if (!doc || !inst) return null;
      if (transform === null) return { refused: `The size of ${inst.id} was not changed: its transform is not in the form the editor writes (translate, then an optional rotate and scale), so the editor leaves it as it is.` };
      if (this.store.lockIn(path) !== null) return { refused: lockedNotice(1, 0) };
      if (transform === inst.node.attributes.transform) return null;
      return exactPlan(doc, `size of ${inst.id} to ${percent} %`, [{ op: 'set', element: inst.id, attribute: 'transform', value: transform }], this.store.selection);
    });
  }
}
