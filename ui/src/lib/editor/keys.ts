export type ActionId =
  | 'undo'
  | 'redo'
  | 'select-all'
  | 'delete'
  | 'duplicate'
  | 'copy'
  | 'cut'
  | 'paste'
  | 'group'
  | 'ungroup'
  | 'forward'
  | 'backward'
  | 'front'
  | 'back'
  | 'align-left'
  | 'align-centre'
  | 'align-right'
  | 'align-top'
  | 'align-middle'
  | 'align-bottom'
  | 'distribute-x'
  | 'distribute-y'
  | 'zoom-in'
  | 'zoom-out'
  | 'zoom-fit'
  | 'zoom-actual'
  | 'grid'
  | 'rename'
  | 'menu'
  | 'enter-group'
  | 'select-parent'
  | 'hide'
  | 'lock';

export const KEYS: Partial<Record<ActionId, string>> = {
  undo: 'Ctrl+Z',
  redo: 'Ctrl+Y',
  'select-all': 'Ctrl+A',
  delete: 'Del',
  duplicate: 'Ctrl+D',
  copy: 'Ctrl+C',
  cut: 'Ctrl+X',
  paste: 'Ctrl+V',
  group: 'Ctrl+G',
  ungroup: 'Ctrl+Shift+G',
  forward: 'PgUp',
  backward: 'PgDn',
  front: 'Home',
  back: 'End',
  'zoom-in': '+',
  'zoom-out': '−',
  'zoom-fit': 'Shift+1',
  'zoom-actual': 'Shift+0',
  grid: '#',
  rename: 'F2',
  menu: 'Shift+F10',
  'enter-group': 'Enter',
  'select-parent': 'Shift+Enter',
  hide: 'H',
  lock: 'L',
};

export type Region = 'bar' | 'tree' | 'tags' | 'page' | 'inspector' | 'diagnostics' | null;

export interface KeyContext {
  typing: boolean;
  region: Region;
}

interface Chord {
  key: string;
  code?: string;
  mod?: boolean;
  shift?: boolean;
  regions?: Region[];
}

const ON_PAGE: Region[] = ['page', null];

const CHORDS: [ActionId, Chord][] = [
  ['undo', { key: 'z', mod: true, shift: false }],
  ['redo', { key: 'y', mod: true }],
  ['redo', { key: 'z', mod: true, shift: true }],
  ['select-all', { key: 'a', mod: true }],
  ['delete', { key: 'Delete', regions: ['page', 'tree', null] }],
  ['delete', { key: 'Backspace', regions: ['page', 'tree', null] }],
  ['duplicate', { key: 'd', mod: true }],
  ['copy', { key: 'c', mod: true }],
  ['cut', { key: 'x', mod: true }],
  ['paste', { key: 'v', mod: true }],
  ['group', { key: 'g', mod: true, shift: false }],
  ['ungroup', { key: 'g', mod: true, shift: true }],
  ['forward', { key: 'PageUp', regions: ON_PAGE }],
  ['backward', { key: 'PageDown', regions: ON_PAGE }],
  ['front', { key: 'Home', regions: ON_PAGE }],
  ['back', { key: 'End', regions: ON_PAGE }],
  ['zoom-in', { key: '+' }],
  ['zoom-in', { key: '=' }],
  ['zoom-out', { key: '-' }],
  ['zoom-fit', { key: '', code: 'Digit1', shift: true }],
  ['zoom-actual', { key: '', code: 'Digit0', shift: true }],
  ['grid', { key: '#' }],
  ['rename', { key: 'F2' }],
  ['menu', { key: 'F10', shift: true, regions: ON_PAGE }],
  ['menu', { key: 'ContextMenu', regions: ON_PAGE }],
  ['enter-group', { key: 'Enter', shift: false, regions: ON_PAGE }],
  ['select-parent', { key: 'Enter', shift: true, regions: ON_PAGE }],
  ['hide', { key: 'h', regions: ['tree', 'page', null] }],
  ['lock', { key: 'l', regions: ['tree', 'page', null] }],
];

export function actionFor(e: Pick<KeyboardEvent, 'key' | 'code' | 'ctrlKey' | 'metaKey' | 'shiftKey' | 'altKey'>, context: KeyContext): ActionId | null {
  if (context.typing || e.altKey) return null;
  const mod = e.ctrlKey || e.metaKey;
  const letter = e.key.length === 1 ? e.key.toLowerCase() : e.key;
  for (const [id, chord] of CHORDS) {
    if (chord.code ? e.code !== chord.code : letter !== chord.key) continue;
    if (Boolean(chord.mod) !== mod) continue;
    if (chord.shift !== undefined && chord.shift !== e.shiftKey) continue;
    if (chord.code === undefined && chord.key.length === 1 && !chord.mod && /[a-z]/.test(chord.key) && e.shiftKey) continue;
    if (chord.regions && !chord.regions.includes(context.region)) continue;
    return id;
  }
  return null;
}

export function titled(label: string, id: ActionId): string {
  const key = KEYS[id];
  return key ? `${label} (${key})` : label;
}
