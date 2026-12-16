import { expect, test } from '@playwright/test';
import { catalogueOf, descendantsOf, recogniseIn, renameEdits } from '../src/lib/editor/instances';
import type { AttributeEdit, Node } from '../src/lib/editor/model';
import { symbolById, SYMBOLS } from '../src/lib/symbols/manifest';
import { placedNode, recognise, withAttribute } from './recognised';
import { sourceOf } from './symbols';

function spec(id: string) {
  const found = symbolById(id);
  if (!found) throw new Error(id);
  return found;
}

function applied(node: Node, edits: AttributeEdit[]): Node {
  return edits.reduce((tree, edit) => (edit.op === 'set' ? withAttribute(tree, edit.element as number[], edit.attribute, edit.value) : tree), node);
}

test('REQ-VIS-026: every library symbol, placed bound or unbound, is recognised as itself by its structure alone', () => {
  for (const s of SYMBOLS) {
    for (const bound of [true, false]) {
      expect(recognise(placedNode(s, 'anything', bound))?.spec.id, `${s.id} bound=${bound}`).toBe(s.id);
    }
  }
});

test('REQ-VIS-026: a hand-drawn group that borrows an instance name is an ordinary group', () => {
  const lookalike: Node = {
    name: 'g',
    attributes: { id: 'pump_centrifugal_1' },
    path: [],
    text: '',
    children: [{ name: 'circle', attributes: { id: 'pump_centrifugal_1-body', cx: '1', cy: '1', r: '1' }, children: [], path: [0], text: '' }],
  };
  expect(recognise(placedNode(spec('pump-centrifugal'), 'pump_centrifugal_1'))?.spec.id).toBe('pump-centrifugal');
  expect(recognise(lookalike)).toBeNull();
  expect(recognise({ ...lookalike, children: [] })).toBeNull();
});

test('REQ-VIS-026: a renamed instance stays recognised with its slots, and one rename carries every part id', () => {
  const pump = spec('pump-centrifugal');
  const placed = placedNode(pump, 'pump_centrifugal_1');
  const inst = recognise(placed);
  if (!inst) throw new Error('not recognised');
  const edits = renameEdits(inst, 'P101');
  expect(edits.map((e) => (e.op === 'set' ? e.value : '')).sort()).toEqual(['P101', 'P101-body', 'P101-fault']);
  const renamed = applied(placed, edits);
  const again = recognise(renamed);
  expect(again?.spec.id).toBe('pump-centrifugal');
  expect(again?.id).toBe('P101');
  expect(again?.slots.map((slot) => [slot.slot.name, slot.bound])).toEqual([['state', 'a.b'], ['fault', 'a.b']]);
  expect(descendantsOf(renamed).map((n) => n.attributes.id).filter(Boolean)).toEqual(['P101-body', 'P101-fault']);
});

test('REQ-VIS-026: a rename updates the references inside the group', () => {
  const vessel = spec('pressure-vessel');
  const placed = placedNode(vessel, 'pressure_vessel_1');
  const references = descendantsOf(placed).flatMap((n) => Object.values(n.attributes)).filter((v) => v.includes('pressure_vessel_1-'));
  expect(references.some((v) => v.startsWith('url(#'))).toBe(true);
  const inst = recognise(placed);
  if (!inst) throw new Error('not recognised');
  const renamed = applied(placed, renameEdits(inst, 'V7'));
  const after = [renamed, ...descendantsOf(renamed)].flatMap((n) => Object.values(n.attributes));
  expect(after.some((v) => v.includes('pressure_vessel_1'))).toBe(false);
  expect(after.some((v) => v.startsWith('url(#V7-'))).toBe(true);
  expect(recognise(renamed)?.spec.id).toBe('pressure-vessel');
});

test('REQ-VIS-026: a structure that fits two symbols is not an instance of either', () => {
  const pump = spec('pump-centrifugal');
  const twin = { ...pump, id: 'pump-twin' };
  const source = sourceOf(pump);
  const both = catalogueOf([
    { spec: pump, source },
    { spec: twin, source: source.replaceAll('pump-centrifugal', 'pump-twin') },
  ]);
  expect(recogniseIn(placedNode(pump, 'p1'), both)).toBeNull();
  expect(recogniseIn(placedNode(pump, 'p1'), catalogueOf([{ spec: pump, source }]))?.spec.id).toBe('pump-centrifugal');
});

test('REQ-VIS-026: a part on the wrong element kind is not offered, and the group is not an instance', () => {
  const pump = spec('pump-centrifugal');
  const placed = placedNode(pump, 'pump_centrifugal_1');
  const bodyPath = placed.children.findIndex((n) => n.attributes.id === 'pump_centrifugal_1-body');
  const wrong: Node = { ...placed, children: placed.children.map((n, i) => (i === bodyPath ? { ...n, name: 'rect' } : n)) };
  expect(recognise(placed)?.spec.id).toBe('pump-centrifugal');
  expect(recognise(wrong)).toBeNull();
});
