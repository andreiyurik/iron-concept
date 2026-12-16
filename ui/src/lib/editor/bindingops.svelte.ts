import type { CommandDefinition, TagInfo } from '../types';
import { changeEdits, COMMAND, COMMAND_VALUE, defaultCommandValue, named, TAG, unbindChanges, type Change } from './bindings';
import { exactPlan } from './exactplan';
import { nodeAt, type Node } from './model';
import { OpsBase } from './opsbase.svelte';
import { lockedNotice } from './selection';
import type { EditorStore } from './store.svelte';
import type { ViewState } from './view.svelte';

export type Changes = Change[] | string;

export interface Catalog {
  tags(): TagInfo[];
  commands(): CommandDefinition[];
}

export interface Acting {
  change(field: string, label: (what: string) => string, changesOf: (node: Node) => Changes): Promise<boolean>;
  set(field: string, attribute: string, value: string | null, what: string): Promise<boolean>;
  bindTag(tag: string): Promise<boolean>;
  bindCommand(command: string, value: string): Promise<boolean>;
  unbind(): Promise<boolean>;
}

export class BindingOps extends OpsBase {
  constructor(
    store: EditorStore,
    view: ViewState,
    readonly catalog: Catalog,
  ) {
    super(store, view);
  }

  tagOf(node: Node): TagInfo | undefined {
    const path = node.attributes[TAG];
    return path ? this.catalog.tags().find((t) => t.path === path) : undefined;
  }

  private change(paths: number[][], field: string, label: (what: string) => string, changesOf: (node: Node) => Changes): Promise<boolean> {
    if (this.store.refusedWhy()) return Promise.resolve(false);
    return this.store.apply(
      () => {
        const doc = this.doc();
        if (!doc) return null;
        const open = paths.filter((p) => this.store.lockIn(p) === null);
        if (open.length === 0) return { refused: lockedNotice(paths.length, 0) };
        const nodes = open.flatMap((p) => nodeAt(doc.root, p) ?? []);
        if (nodes.length === 0) return { refused: 'Select an element first.' };
        const each = nodes.map((n) => changesOf(n));
        const why = each.find((c): c is string => typeof c === 'string');
        if (why) return { refused: `${why[0].toUpperCase()}${why.slice(1)}; nothing was written.` };
        const edits = nodes.flatMap((n, i) => changeEdits([n], each[i] as Change[]));
        if (edits.length === 0) return null;
        const note = open.length < paths.length ? lockedNotice(paths.length - open.length, open.length) : undefined;
        return exactPlan(doc, label(named(nodes)), edits, this.store.selection, note);
      },
      { target: paths[0] ?? [], field },
    );
  }

  for(paths: number[][]): Acting {
    const change = (field: string, label: (what: string) => string, changesOf: (node: Node) => Changes) => this.change(paths, field, label, changesOf);
    return {
      change,
      set: (field, attribute, value, what) => change(field, (n) => (value === null ? `removal of the ${what} of ${n}` : `setting of the ${what} of ${n} to "${value}"`), () => [[attribute, value]]),
      bindTag: (tag) => change('tag', (n) => `binding of ${n} to ${tag}`, () => [[TAG, tag]]),
      bindCommand: (command, value) =>
        change(
          'command',
          (n) => `binding of ${n} to the command ${command} = ${value}`,
          () => [
            [COMMAND, command],
            [COMMAND_VALUE, value],
          ],
        ),
      unbind: () => change('tag', (n) => `removal of the binding of ${n}`, unbindChanges),
    };
  }

  selected(): Acting {
    return this.for(this.targets);
  }

  bindCommandAt(path: number[], command: string): Promise<boolean> {
    const known = this.catalog.commands().find((c) => c.command === command);
    if (!known) {
      this.store.notice = `No command named ${command}.`;
      return Promise.resolve(false);
    }
    this.store.select(path);
    return this.for([path]).bindCommand(command, defaultCommandValue(known));
  }

  setText(path: number[], text: string): Promise<boolean> {
    if (this.store.refusedWhy()) return Promise.resolve(false);
    return this.store.apply(
      () => {
        const doc = this.doc();
        const node = doc ? nodeAt(doc.root, path) : undefined;
        if (!doc || !node) return null;
        if (this.store.lockIn(path) !== null) return { refused: 'It is locked: unlock it in the tree (L) to change its text.' };
        if (node.children.length > 0) return { refused: `${named([node])} holds other elements; change their text one by one.` };
        if (node.text === text) return null;
        return exactPlan(doc, `setting of the text of ${named([node])} to "${text}"`, [{ op: 'set', element: node.attributes.id ?? path, text }], this.store.selection);
      },
      { target: path, field: 'text' },
    );
  }
}
