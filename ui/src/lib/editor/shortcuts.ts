import { KEYS, type ActionId } from './keys';

export interface Shortcut {
  action: string;
  keys: string;
}

export interface ShortcutGroup {
  title: string;
  shortcuts: Shortcut[];
}

const key = (id: ActionId): string => KEYS[id] ?? '';

export const SHORTCUT_GROUPS: ShortcutGroup[] = [
  {
    title: 'Selection',
    shortcuts: [
      { action: 'Select all', keys: key('select-all') },
      { action: 'Deselect, or disarm an insert tool', keys: 'Esc' },
      { action: 'Add to or remove from the selection', keys: 'Shift+click' },
      { action: 'Select what a drag on empty page touches', keys: 'Drag' },
      { action: 'Into a group', keys: key('enter-group') },
      { action: 'Out of a group', keys: key('select-parent') },
      { action: 'Select in the element tree', keys: 'Up, Down, Home, End' },
    ],
  },
  {
    title: 'Arrange',
    shortcuts: [
      { action: 'Nudge by one grid step', keys: 'Arrows' },
      { action: 'Nudge by ten steps', keys: 'Shift+Arrows' },
      { action: 'Resize by key', keys: 'Alt+Arrows' },
      { action: 'Constrain to an axis, keep proportion', keys: 'Shift+drag' },
      { action: 'Resize or move from the centre', keys: 'Alt+drag' },
      { action: 'Release snapping while dragging', keys: 'Ctrl+drag' },
      { action: 'Group', keys: key('group') },
      { action: 'Ungroup', keys: key('ungroup') },
      { action: 'Bring to front, forward', keys: `${key('front')}, ${key('forward')}` },
      { action: 'Send backward, to back', keys: `${key('backward')}, ${key('back')}` },
      { action: 'Hide in the editor', keys: key('hide') },
      { action: 'Lock in the editor', keys: key('lock') },
    ],
  },
  {
    title: 'View',
    shortcuts: [
      { action: 'Zoom in, out', keys: `${key('zoom-in')}, ${key('zoom-out')}` },
      { action: 'Zoom around the pointer', keys: 'Ctrl+wheel' },
      { action: 'Fit the page', keys: key('zoom-fit') },
      { action: 'Zoom to 100 %', keys: key('zoom-actual') },
      { action: 'Pan', keys: 'Space+drag' },
      { action: 'Show the grid and snap to it', keys: key('grid') },
      { action: 'Switch between Edit and Run', keys: 'Ctrl+Enter' },
      { action: 'Cycle the regions', keys: 'F6, Shift+F6' },
      { action: 'Place the focused palette object at the centre', keys: 'Enter, double-click' },
      { action: 'This list', keys: '?' },
    ],
  },
  {
    title: 'Edit',
    shortcuts: [
      { action: 'Undo', keys: key('undo') },
      { action: 'Redo', keys: `${key('redo')}, Ctrl+Shift+Z` },
      { action: 'Cut, copy, paste', keys: `${key('cut')}, ${key('copy')}, ${key('paste')}` },
      { action: 'Duplicate', keys: key('duplicate') },
      { action: 'Delete', keys: key('delete') },
      { action: 'Rename (the id)', keys: key('rename') },
      { action: 'Edit a text', keys: 'Double-click' },
      { action: 'Context menu', keys: `Right-click, ${key('menu')}` },
      { action: 'Confirm that everything is written', keys: 'Ctrl+S' },
    ],
  },
];
