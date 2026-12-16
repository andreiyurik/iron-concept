import { clipboard } from './clipboard';
import type { Point } from './geometry';
import { KEYS, titled, type ActionId } from './keys';
import { drawn } from './model';
import type { Operations } from './operations.svelte';
import { samePath, topmost } from './selection';
import { cannotUngroup } from './structure';

export interface Action {
  id: ActionId;
  label: string;
  key: string | undefined;
  title: string;
  why: () => string | null;
  run: (at?: Point | null) => void;
}

export interface Hooks {
  rename: () => void;
  menu: () => void;
  hide: () => void;
  lock: () => void;
}

export function buildActions(ops: Operations, hooks: Hooks): Map<ActionId, Action> {
  const { store, view } = ops;
  const editable = () => (store.editable ? null : store.readOnly || (store.mode === 'run' ? 'Run mode: switch to Edit (Ctrl+Enter) to change the mimic.' : 'The mimic is not open.'));
  const some = () => editable() ?? (store.selection.length > 0 ? null : 'Select an element first.');
  const many = (n: number, what: string) => () => some() ?? (topmost(store.selection).length >= n ? null : `${what} needs ${n === 2 ? 'two' : 'three'} or more selected elements.`);
  const one = () => some() ?? (store.selection.length === 1 ? null : 'Select one element.');
  const shared = () => {
    const t = topmost(store.selection);
    return t.every((p) => samePath(p.slice(0, -1), t[0].slice(0, -1))) ? null : 'Group elements that share one parent: the selection lies in different groups.';
  };
  const list: [ActionId, string, () => string | null, (at?: Point | null) => void][] = [
    ['undo', 'Undo', () => editable() ?? (store.undoStack.length > 0 ? null : 'Nothing to undo.'), () => void store.undo()],
    ['redo', 'Redo', () => editable() ?? (store.redoStack.length > 0 ? null : 'Nothing to redo.'), () => void store.redo()],
    ['select-all', 'Select all', () => (store.mode === 'edit' ? null : 'Run mode.'), () => ops.selectAll()],
    ['cut', 'Cut', some, () => void ops.cut()],
    ['copy', 'Copy', () => (store.selection.length > 0 ? null : 'Select an element first.'), () => void ops.copy()],
    ['paste', 'Paste', () => editable() ?? (clipboard() ? null : 'Nothing to paste: copy or cut an element first.'), (at) => void ops.paste(at === undefined ? store.pointerAt : at)],
    ['duplicate', 'Duplicate', some, () => void ops.duplicate()],
    ['delete', 'Delete', some, () => void ops.remove()],
    ['forward', 'Bring forward', some, () => void ops.order('forward')],
    ['backward', 'Send backward', some, () => void ops.order('backward')],
    ['front', 'Bring to front', some, () => void ops.order('front')],
    ['back', 'Send to back', some, () => void ops.order('back')],
    ['group', 'Group', () => some() ?? shared(), () => void ops.group()],
    ['ungroup', 'Ungroup', () => one() ?? (store.selectedNode ? cannotUngroup(store.selectedNode) : null), () => void ops.ungroup()],
    ['align-left', 'Align left edges', some, () => ops.align('left')],
    ['align-centre', 'Align centres', some, () => ops.align('centre')],
    ['align-right', 'Align right edges', some, () => ops.align('right')],
    ['align-top', 'Align top edges', some, () => ops.align('top')],
    ['align-middle', 'Align middles', some, () => ops.align('middle')],
    ['align-bottom', 'Align bottom edges', some, () => ops.align('bottom')],
    ['distribute-x', 'Distribute horizontally', many(3, 'Distributing'), () => ops.distribute('x')],
    ['distribute-y', 'Distribute vertically', many(3, 'Distributing'), () => ops.distribute('y')],
    ['zoom-in', 'Zoom in', () => null, () => view.zoomBy(1)],
    ['zoom-out', 'Zoom out', () => null, () => view.zoomBy(-1)],
    ['zoom-fit', 'Zoom to fit the page', () => null, () => view.fit()],
    ['zoom-actual', 'Zoom to 100 %', () => null, () => view.actual()],
    ['grid', 'Show the grid and snap to it', () => null, () => view.toggleGrid()],
    ['rename', 'Name (the id)', one, () => hooks.rename()],
    ['menu', 'More actions', () => null, () => hooks.menu()],
    ['enter-group', 'Select inside the group', () => (store.selectedNode?.children.some(drawn) ? null : 'Select a group first.'), () => ops.enterGroup()],
    ['select-parent', 'Select the parent group', () => ((store.selected?.length ?? 0) > 1 ? null : 'Select an element inside a group first.'), () => ops.selectParent()],
    ['hide', 'Hide in the editor', () => (store.selection.length > 0 ? null : 'Select an element first.'), () => hooks.hide()],
    ['lock', 'Lock in the editor', () => (store.selection.length > 0 ? null : 'Select an element first.'), () => hooks.lock()],
  ];
  return new Map(list.map(([id, label, why, run]) => [id, { id, label, key: KEYS[id], title: titled(label, id), why, run }]));
}
