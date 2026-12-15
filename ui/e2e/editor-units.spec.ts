import { expect, test } from '@playwright/test';
import { addressLabel, addressOf, inverse, matches, moveEdits, type Node, position, shifted, translated, viewBoxOf } from '../src/lib/editor/model';

function node(name: string, attributes: Record<string, string>, path = [3], children: Node[] = []): Node {
  return { name, attributes, children, path, text: '' };
}

function tree(...children: Node[]): Node {
  return node('svg', { viewBox: '0 0 640 320' }, [], children);
}

test('an element is addressed by its id, or by its child-element position when it has none', () => {
  expect(addressOf(node('circle', { id: 'pump' }))).toBe('pump');
  expect(addressOf(node('circle', {}, [14, 1]))).toEqual([14, 1]);
  expect(addressLabel(node('circle', {}, [7]))).toBe('/7');
  expect(addressLabel(node('g', { id: 'run' }, [14]))).toBe('#run');
});

test('the inverse of a set restores the old value, of a new attribute removes it, in reverse order', () => {
  const circle = node('circle', { cx: '260', 'data-iron-tag': 'pump_1.running' }, [0]);
  const root = tree(circle);
  expect(
    inverse(root, [
      { op: 'set', element: [0], attribute: 'data-iron-tag', value: 'pump_1.fault' },
      { op: 'set', element: [0], attribute: 'transform', value: 'translate(1 2)' },
      { op: 'set', element: [0], attribute: 'transform', value: 'translate(3 4)' },
    ]),
  ).toEqual([
    { op: 'set', element: [0], attribute: 'transform', value: 'translate(1 2)' },
    { op: 'remove', element: [0], attribute: 'transform' },
    { op: 'set', element: [0], attribute: 'data-iron-tag', value: 'pump_1.running' },
  ]);
  expect(inverse(tree(node('rect', { id: 'tank', x: '4' }, [0])), [{ op: 'remove', element: 'tank', attribute: 'x' }])).toEqual([
    { op: 'set', element: 'tank', attribute: 'x', value: '4' },
  ]);
});

test('a move sets the own position of a shape, only on the axes that changed', () => {
  expect(moveEdits(node('circle', { cx: '260', cy: '220' }, [7]), { dx: 12, dy: 0 })).toEqual([{ op: 'set', element: [7], attribute: 'cx', value: '272' }]);
  expect(moveEdits(node('rect', { x: '40', y: '40' }), { dx: -5, dy: 2.5 })).toEqual([
    { op: 'set', element: [3], attribute: 'x', value: '35' },
    { op: 'set', element: [3], attribute: 'y', value: '42.5' },
  ]);
  expect(moveEdits(node('line', { x1: '0', y1: '0', x2: '10', y2: '5' }), { dx: 1, dy: 1 }).map((e) => e.op === 'set' && `${e.attribute}=${e.value}`)).toEqual([
    'x1=1',
    'y1=1',
    'x2=11',
    'y2=6',
  ]);
  expect(moveEdits(node('text', { x: '10 20, 30', y: '5' }), { dx: 1, dy: 0 })).toEqual([{ op: 'set', element: [3], attribute: 'x', value: '11 21, 31' }]);
  expect(moveEdits(node('ellipse', {}), { dx: 0, dy: 4 })).toEqual([{ op: 'set', element: [3], attribute: 'cy', value: '4' }]);
});

test('a group, a path, a transformed shape or one with a non-numeric position moves by a leading translate', () => {
  const set = (value: string) => [{ op: 'set', element: [3], attribute: 'transform', value }];
  expect(moveEdits(node('g', {}), { dx: 10, dy: -4 })).toEqual(set('translate(10 -4)'));
  expect(moveEdits(node('path', { transform: 'translate(10,20) rotate(5)' }), { dx: 1, dy: 2 })).toEqual(set('translate(11 22) rotate(5)'));
  expect(moveEdits(node('polygon', { transform: 'rotate(45)' }), { dx: 1, dy: 2 })).toEqual(set('translate(1 2) rotate(45)'));
  expect(moveEdits(node('rect', { x: '1', transform: 'scale(2)' }), { dx: 3, dy: 0 })).toEqual(set('translate(3 0) scale(2)'));
  expect(moveEdits(node('rect', { x: '50%', y: '0' }), { dx: 3, dy: 0 })).toEqual(set('translate(3 0)'));
  expect(moveEdits(node('title', {}), { dx: 3, dy: 0 })).toEqual([]);
  expect(moveEdits(node('svg', {}, []), { dx: 3, dy: 0 })).toEqual([]);
});

test('translate and number lists keep their separators and avoid float noise', () => {
  expect(translated('translate(5)', { dx: 0.1, dy: 0.2 })).toBe('translate(5.1 0.2)');
  expect(translated('  ', { dx: 1, dy: 1 })).toBe('translate(1 1)');
  expect(shifted('0.1', 0.2)).toBe('0.3');
  expect(shifted('1e2', 1)).toBe('101');
  expect(shifted('auto', 1)).toBeNull();
});

test('the readout names what a move writes', () => {
  expect(position(node('circle', { cx: '260', cy: '220' }), { dx: 12, dy: 0 })).toEqual([
    ['cx', '272'],
    ['cy', '220'],
  ]);
  expect(position(node('g', {}), null)).toEqual([['transform', 'none']]);
  expect(position(node('g', {}), { dx: 2, dy: 3 })).toEqual([['transform', 'translate(2 3)']]);
});

test('the page size comes from the viewBox, then width and height', () => {
  expect(viewBoxOf(tree())).toEqual([0, 0, 640, 320]);
  expect(viewBoxOf(node('svg', { width: '200px', height: '100' }, []))).toEqual([0, 0, 200, 100]);
  expect(viewBoxOf(node('svg', { viewBox: '0 0 0 0' }, []))).toEqual([0, 0, 100, 100]);
});

test('the tag search matches every word in path, type and unit', () => {
  expect(matches('station.discharge_pressure float32 bar', 'pres bar')).toBe(true);
  expect(matches('station.discharge_pressure float32 bar', 'pres bool')).toBe(false);
  expect(matches('pump_1.running bool', '')).toBe(true);
});
