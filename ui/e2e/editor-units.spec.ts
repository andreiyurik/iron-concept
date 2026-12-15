import { expect, test } from '@playwright/test';
import { editorGate } from '../src/lib/editor/gate';
import { boxThrough, pick, pixelBox } from '../src/lib/editor/geometry';
import { Gestures, type Target } from '../src/lib/editor/gestures';
import { addressLabel, addressOf, countOf, inverse, matches, moveEdits, type Node, number, patchOf, position, sameTree, shifted, stillServes, translated, viewBoxOf } from '../src/lib/editor/model';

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

test('a move that rounds to no change writes nothing; numbers are plain decimals; an exponent translate is read', () => {
  expect(moveEdits(node('circle', { cx: '260', cy: '220' }), { dx: 0.0004, dy: -0.0001 })).toEqual([]);
  expect(moveEdits(node('g', { transform: 'translate(10 20)' }), { dx: 0.0002, dy: 0 })).toEqual([]);
  expect(moveEdits(node('rect', { x: '260', y: '5' }), { dx: 0, dy: 1 })).toEqual([{ op: 'set', element: [3], attribute: 'y', value: '6' }]);
  expect(number(1e21)).toBe('1000000000000000000000');
  expect(number(1e-7)).toBe('0');
  expect(number(-0.0001)).toBe('0');
  expect(number(12.34567)).toBe('12.346');
  expect(translated('translate(1e2 -2.5e-1) scale(2)', { dx: 1, dy: 1 })).toBe('translate(101 0.75) scale(2)');
  expect(moveEdits(node('path', { transform: 'translate(1E3,0)' }), { dx: -1000, dy: 0 })).toEqual([
    { op: 'set', element: [3], attribute: 'transform', value: 'translate(0 0)' },
  ]);
  expect(countOf(tree(node('g', {}, [0], [node('rect', {}, [0, 0])])))).toBe(3);
});

test('the overlay maps through the full matrix, so a non-uniform scale places boxes right', () => {
  const none = { a: 2, b: 0, c: 0, d: 0.5, e: 10, f: 20 };
  expect(pixelBox(none, { x: 10, y: 40, width: 20, height: 20 })).toEqual({ x: 30, y: 40, width: 40, height: 10 });
  expect(pixelBox(none, { x: 10, y: 40, width: 20, height: 20 }, { dx: 5, dy: -20 })).toEqual({ x: 40, y: 30, width: 40, height: 10 });
  const turned = boxThrough({ a: 0, b: 1, c: -1, d: 0, e: 0, f: 0 }, { x: 0, y: 0, width: 10, height: 4 });
  expect(turned).toEqual({ x: -4, y: 0, width: 4, height: 10 });
});

test('a click selects the top-level element, or a nested one already selected', () => {
  expect(pick([14, 1], null)).toEqual([14]);
  expect(pick([14, 1], [14, 1])).toEqual([14, 1]);
  expect(pick([14, 1, 0], [14, 1])).toEqual([14, 1]);
  expect(pick([], null)).toBeNull();
});

test('the edit route opens only under iron dev for an engineer or above', () => {
  expect(editorGate('engineer', true, 'live')).toBe('open');
  expect(editorGate('admin', true, 'reconnecting')).toBe('open');
  expect(editorGate('operator', true, 'live')).toBe('refused');
  expect(editorGate('viewer', true, 'live')).toBe('refused');
  expect(editorGate('admin', false, 'live')).toBe('refused');
  expect(editorGate('admin', false, 'connecting')).toBe('wait');
});

function fake(): Target & { log: string[]; offset: { path: number[]; dx: number; dy: number } | null } {
  const log: string[] = [];
  const target = {
    log,
    selected: null as number[] | null,
    offset: null as { path: number[]; dx: number; dy: number } | null,
    editable: true,
    dragging: null as string | null,
    dropTarget: null as number[] | null,
    select: (path: number[] | null) => {
      target.selected = path;
    },
    deselect: () => log.push('deselect'),
    drag: (path: number[], dx: number, dy: number) => {
      target.offset = dx === 0 && dy === 0 ? null : { path, dx, dy };
    },
    commitMove: async () => {
      log.push('commit');
    },
    nudge: (dx: number, dy: number) => log.push(`nudge ${dx} ${dy}`),
    check: async (path: number[], tag: string) => log.push(`check ${path.join('/')} ${tag}`),
    bind: async (path: number[], tag: string) => {
      log.push(`bind ${path.join('/')} ${tag}`);
    },
  };
  return target;
}

test('a drag commits once on release; Esc, a lost capture or a second pointer cancel it with nothing sent', () => {
  const target = fake();
  const gestures = new Gestures(target);
  expect(gestures.press([7], 1, { x: 0, y: 0 }, true)).toBe(true);
  gestures.move(1, { x: 12.4, y: 3.6 }, false);
  gestures.move(2, { x: 99, y: 99 }, false);
  expect(target.offset).toEqual({ path: [7], dx: 12, dy: 4 });
  gestures.release(1);
  expect(target.log).toEqual(['commit']);

  target.offset = null;
  gestures.press([7], 1, { x: 0, y: 0 }, true);
  gestures.move(1, { x: 30, y: 2 }, true);
  expect(target.offset).toEqual({ path: [7], dx: 30, dy: 0 });
  expect(gestures.cancel()).toBe(true);
  expect(target.offset).toBeNull();
  gestures.release(1);

  gestures.press([7], 1, { x: 0, y: 0 }, true);
  gestures.move(1, { x: 5, y: 5 }, false);
  expect(gestures.press([3], 2, { x: 0, y: 0 }, true)).toBe(false);
  expect(target.offset).toBeNull();
  expect(gestures.active).toBe(false);
  expect(target.log).toEqual(['commit']);
});

test('a dragged tag is dry-run only on the element it rests on', async () => {
  const target = fake();
  target.dragging = 'pump_1.fault';
  const gestures = new Gestures(target, 40);
  gestures.over([3]);
  gestures.over([5]);
  gestures.over([7]);
  await new Promise((r) => setTimeout(r, 100));
  expect(target.log).toEqual(['check 7 pump_1.fault']);
  gestures.drop();
  expect(target.log).toEqual(['check 7 pump_1.fault', 'bind 7 pump_1.fault']);
  expect(target.dragging).toBeNull();
});

test('an attribute edit patches the tree as the answered file reads, a binding or a filled rect is drawn again', () => {
  const before = tree(node('g', { id: 'group' }, [0], [node('circle', { cx: '1' }, [0, 0])]), node('rect', { x: '4', 'data-iron-fill': 'vertical' }, [1]));
  const answered = tree(node('g', { id: 'group', transform: 'translate(1 2)' }, [0], [node('circle', {}, [0, 0])]), node('rect', { x: '4', 'data-iron-fill': 'vertical' }, [1]));
  const patch = patchOf(before, [
    { op: 'set', element: 'group', attribute: 'transform', value: 'translate(1 2)' },
    { op: 'remove', element: [0, 0], attribute: 'cx' },
  ]);
  expect(patch?.changes).toEqual([
    { path: [0], attribute: 'transform', value: 'translate(1 2)' },
    { path: [0, 0], attribute: 'cx', value: null },
  ]);
  expect(sameTree(patch?.tree as Node, answered)).toBe(true);
  expect(sameTree(before, answered)).toBe(false);
  expect(patchOf(before, [{ op: 'set', element: [0], attribute: 'data-iron-tag', value: 'a.b' }])).toBeNull();
  expect(patchOf(before, [{ op: 'set', element: [1], attribute: 'x', value: '5' }])).toBeNull();
  expect(patchOf(before, [{ op: 'set', element: 'nowhere', attribute: 'x', value: '5' }])).toBeNull();
  for (const attribute of ['aria-label', 'role', 'tabindex', 'class', 'style', 'id']) {
    expect(patchOf(before, [{ op: 'set', element: [0], attribute, value: 'x' }]), attribute).toBeNull();
  }
});

test('the editor skips a dev status that serves its own write, and reads again after anything else', () => {
  const served = { generation: 4, config: 'abc' };
  expect(stillServes({ generation: 4, config: 'abc', status: 'ok' }, served)).toBe(true);
  expect(stillServes({ generation: 3, config: 'old', status: 'ok' }, served)).toBe(true);
  expect(stillServes({ generation: 4, config: 'other', status: 'ok' }, served)).toBe(false);
  expect(stillServes({ generation: 5, config: 'abc', status: 'ok' }, served)).toBe(false);
  expect(stillServes({ generation: 4, config: 'abc', status: 'invalid' }, served)).toBe(false);
  expect(stillServes({ generation: 1, config: 'abc', status: 'ok' }, null), 'nothing is known served after a reconnect').toBe(false);
});
