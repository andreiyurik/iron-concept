import { expect, test } from '@playwright/test';
import { alignOffsets, distributeOffsets, referenceOf } from '../src/lib/editor/arrange';
import { placement } from '../src/lib/editor/clipboard';
import { definitions, inheritedAt, offsetsInto, pastePlan } from '../src/lib/editor/paste';
import { rowText } from '../src/lib/editor/describe';
import { deltaInto, invert, multiply, type Matrix } from '../src/lib/editor/geometry';
import { actionFor } from '../src/lib/editor/keys';
import type { Node } from '../src/lib/editor/model';
import { cannotResize, resizedBox, scaleEdits } from '../src/lib/editor/resize';
import { snapMove } from '../src/lib/editor/snap';
import { idsOf, reindented, sourceAt, sourceTree, uniqueIds, withIds } from '../src/lib/editor/source';
import { afterAdd, afterRemove, cannotUngroup, deletePlan, duplicatePlan, groupPlan, orderPlan, ungroupPlan, type Doc, type Plan, type Planned } from '../src/lib/editor/structure';
import { replayed, undoBetween } from '../src/lib/editor/textedits';
import { doc, operations, PUMP_STATION, SHAPES, tree } from './shapes';
import { fitView, revealed, stepScale, toPage, toStage, zoomAt } from '../src/lib/editor/zoom';

function plan(planned: Planned): Plan {
  if ('refused' in planned) throw new Error(planned.refused);
  return planned;
}

function roundTrip(text: string, p: Plan): string | null {
  const done = replayed(text, p.edits);
  expect(done, 'the plan applies').not.toBeNull();
  expect(done).toBe(p.expect);
  return replayed(done as string, p.undo);
}

const node = (name: string, attributes: Record<string, string>, path = [1]): Node => ({ name, attributes, children: [], path, text: '' });
const translate = (e: number, f: number): Matrix => ({ a: 1, b: 0, c: 0, d: 1, e, f });

test('the source scanner finds each element’s exact bytes, multi-line opening tags and comments included', () => {
  const root = sourceTree(PUMP_STATION);
  const circle = root && sourceAt(root, [7, 0]);
  expect(circle && PUMP_STATION.slice(circle.span.start, circle.span.end)).toBe(
    '<circle data-iron-tag="pump_1.running" data-iron-class-true="state-on" data-iron-class-false="state-off"\n            cx="260" cy="220" r="30" fill="#f4f5f7" stroke="currentColor" stroke-width="3"/>',
  );
  const run = root && sourceAt(root, [13, 1]);
  expect(run && PUMP_STATION.slice(run.span.start, run.span.end)).toBe('<text x="405" y="86" text-anchor="middle" font-weight="bold" fill="#111827">RUN</text>');
  const tricky = `<svg xmlns="http://www.w3.org/2000/svg"><!-- <rect/> --><?pi x?><text a='1 > 0'><![CDATA[<b>]]></text><g/></svg>`;
  const t = sourceTree(tricky);
  expect(t?.children.map((c) => c.name)).toEqual(['text', 'g']);
  expect(t && tricky.slice(t.children[0].attributes[0].value.start, t.children[0].attributes[0].value.end)).toBe('1 > 0');
});

test('a fragment moved to another depth is re-indented only where whitespace is markup, never inside a text', () => {
  const text = '<svg>\n  <g>\n    <text x="1"\n          y="2">a\n  b</text>\n  </g>\n</svg>';
  const t = sourceTree(text);
  const inner = t && sourceAt(t, [0, 0]);
  expect(inner && reindented(text, inner, '    ', '  ')).toBe('<text x="1"\n        y="2">a\n  b</text>');
  const g = t && sourceAt(t, [0]);
  expect(g && reindented(text, g, '  ', '    ')).toBe('<g>\n      <text x="1"\n            y="2">a\n  b</text>\n    </g>');
  const quoted = '<svg>\n  <path d="M0 0\n    L1 1"\n        id="p"/>\n</svg>';
  const path = sourceTree(quoted)?.children[0];
  expect(path && reindented(quoted, path, '  ', '    '), 'a line break inside a value is the value’s').toBe('<path d="M0 0\n    L1 1"\n          id="p"/>');
});

test('REQ-VIS-028: a copy gets ids unique in the target, and its own url(#…) and href references follow them', () => {
  const taken = new Set(['pump', 'pump-2', 'grad']);
  const rename = uniqueIds(taken, ['pump', 'grad', 'free']);
  expect([...rename]).toEqual([
    ['pump', 'pump-3'],
    ['grad', 'grad-2'],
  ]);
  const fragment = `<g id="pump"><linearGradient id="grad"/><rect fill="url(#grad)" style="fill:url(#grad)"/><use href="#pump"/></g>`;
  expect(withIds(fragment, rename)).toBe(`<g id="pump-3"><linearGradient id="grad-2"/><rect fill="url(#grad-2)" style="fill:url(#grad-2)"/><use href="#pump-3"/></g>`);
  expect(idsOf(fragment, sourceTree(fragment) as never)).toEqual(['pump', 'grad']);
});

test('addresses after an add or a remove shift only the later siblings and their descendants', () => {
  expect(afterRemove([7, 1], [5])).toEqual([6, 1]);
  expect(afterRemove([5, 1], [5])).toBeNull();
  expect(afterRemove([4], [5])).toEqual([4]);
  expect(afterRemove([14, 3], [14, 1])).toEqual([14, 2]);
  expect(afterAdd([7], [], 7)).toEqual([8]);
  expect(afterAdd([6, 2], [], 7)).toEqual([6, 2]);
  expect(afterAdd([14, 1], [14], 0)).toEqual([14, 2]);
});

test('a deletion removes the topmost elements last-first, and its undo adds their exact bytes back first-first', () => {
  const p = plan(deletePlan(doc(PUMP_STATION), [[14], [7], [14, 1]]));
  expect(p.edits).toEqual([
    { op: 'remove', element: [14] },
    { op: 'remove', element: [7] },
  ]);
  expect(p.undo.map((e) => e.op === 'add' && [e.parent, e.index, e.fragment.slice(0, 20)])).toEqual([
    [[], 7, '<g id="pump_1">\n    '],
    [[], 14, '<g data-iron-command'],
  ]);
  expect('refused' in deletePlan(doc(PUMP_STATION), [])).toBe(true);
});

test('z-order is the place among siblings: a move is a remove and an add of the same bytes, and the undo moves it back', () => {
  const d = doc(PUMP_STATION);
  const front = plan(orderPlan(d, [[7]], 'front'));
  const circle = front.edits[1].op === 'add' ? front.edits[1].fragment : '';
  expect(front.edits).toEqual([
    { op: 'remove', element: [7] },
    { op: 'add', parent: [], index: 14, fragment: circle },
  ]);
  expect(front.undo[0]).toEqual({ op: 'remove', element: [14] });
  expect(front.undo[1]).toMatchObject({ op: 'add', parent: [], index: 7, fragment: circle, exact: { before: '  ', after: '\n' } });
  expect(roundTrip(PUMP_STATION, front)).toBe(PUMP_STATION);
  expect(front.select).toEqual([[14]]);
  expect(plan(orderPlan(d, [[7]], 'forward')).edits[1]).toMatchObject({ op: 'add', index: 8 });
  expect(plan(orderPlan(d, [[7]], 'back')).edits[1], 'behind every drawn sibling, still after the title').toMatchObject({ op: 'add', index: 1 });
  expect(plan(orderPlan(d, [[7], [8]], 'backward')).select).toEqual([[6], [7]]);
  expect('refused' in orderPlan(d, [[14]], 'front')).toBe(true);
  const nested = plan(orderPlan(d, [[14], [13, 0]], 'forward'));
  expect(nested.select, 'a nested reorder follows its group when the group moved').toEqual([[13, 1], [14]]);
});

test('a group wraps siblings in a g at the topmost one’s place, re-indented; ungroup refuses what it cannot do exactly', () => {
  const d = doc(PUMP_STATION);
  const g = plan(groupPlan(d, [[14], [13]]));
  expect(g.edits[0]).toMatchObject({ op: 'add', parent: [], index: 15 });
  expect(g.edits.slice(1)).toEqual([
    { op: 'remove', element: [14] },
    { op: 'remove', element: [13] },
  ]);
  const fragment = g.edits[0].op === 'add' ? g.edits[0].fragment : '';
  expect(fragment.split('\n')[0]).toBe('<g>');
  expect(fragment.split('\n')[1]).toBe('    <g data-iron-command="pump_1.run" data-iron-command-value="true">');
  expect(fragment.split('\n')[2]).toBe('      <rect x="360" y="60" width="90" height="40" rx="6" fill="#f3f4f6" stroke="currentColor" stroke-width="2"/>');
  expect(fragment.endsWith('\n  </g>')).toBe(true);
  expect(g.undo.map((e) => e.op === 'add' ? `add ${e.index}` : `remove ${String(e.element)}`)).toEqual(['add 13', 'add 14', 'remove 15']);
  expect(g.select).toEqual([[13]]);
  expect('refused' in groupPlan(d, [[13, 0], [7]])).toBe(true);
  expect(cannotUngroup(d.root.children[13])).toContain('data-iron-command');
  expect(cannotUngroup({ ...node('g', { class: 'x' }), children: [node('rect', {})] })).toContain('class');
  expect(cannotUngroup({ ...node('g', { transform: 'rotate(5)' }), children: [node('rect', {})] })).toContain('only a translate');
});

test('ungroup moves the children up, carries inherited paint, and applies a translate exactly to each child', () => {
  const text = '<svg xmlns="http://www.w3.org/2000/svg">\n  <title>t</title>\n  <g transform="translate(10 5)" fill="#ff0000">\n    <rect x="1" y="2" width="3" height="4"/>\n    <circle id="c" cx="5" cy="5" r="1" fill="#000000" transform="rotate(9)"/>\n  </g>\n</svg>\n';
  const p = plan(ungroupPlan(doc(text), [1]));
  expect(p.edits).toEqual([
    { op: 'add', parent: [], index: 1, fragment: '<rect x="1" y="2" width="3" height="4"/>' },
    { op: 'add', parent: [], index: 2, fragment: '<circle id="c" cx="5" cy="5" r="1" fill="#000000" transform="rotate(9)"/>' },
    { op: 'remove', element: [3] },
    { op: 'set', element: [1], attribute: 'fill', value: '#ff0000' },
    { op: 'set', element: [1], attribute: 'x', value: '11' },
    { op: 'set', element: [1], attribute: 'y', value: '7' },
    { op: 'set', element: 'c', attribute: 'transform', value: 'translate(10 5) rotate(9)' },
  ]);
  expect(roundTrip(text, p)).toBe(text);
  expect(p.select).toEqual([[1], [2]]);
});

test('a duplicate goes right after its source, ids renamed, moved by one step in its parent’s units; paste adds at the top', () => {
  const text = '<svg xmlns="http://www.w3.org/2000/svg">\n  <rect id="a" x="0" y="0" width="5" height="5"/>\n  <g transform="scale(2)"><circle cx="1" cy="1" r="1"/></g>\n</svg>';
  const d = doc(text);
  const p = plan(duplicatePlan(d, [[0], [1, 0]], (path) => (path.length > 1 ? deltaInto(invert({ a: 2, b: 0, c: 0, d: 2, e: 0, f: 0 }) as Matrix, { dx: 10, dy: 10 }) : { dx: 10, dy: 10 })));
  expect(p.edits).toEqual([
    { op: 'add', parent: [1], index: 1, fragment: '<circle cx="1" cy="1" r="1"/>' },
    { op: 'set', element: [1, 1], attribute: 'cx', value: '6' },
    { op: 'set', element: [1, 1], attribute: 'cy', value: '6' },
    { op: 'add', parent: [], index: 1, fragment: '<rect id="a-2" x="0" y="0" width="5" height="5"/>' },
    { op: 'set', element: 'a-2', attribute: 'x', value: '10' },
    { op: 'set', element: 'a-2', attribute: 'y', value: '10' },
  ]);
  expect(p.select).toEqual([[1], [2, 1]]);
  expect(p.undo.filter((e) => e.op === 'remove' && !('attribute' in e)), 'each copy removed where it stood when it was added').toEqual([
    { op: 'remove', element: [1] },
    { op: 'remove', element: [1, 1] },
  ]);
  expect(roundTrip(text, p)).toBe(text);
  const clip = { mimic: 'other', pastes: 0, defs: {}, missing: [], items: [{ fragment: '<rect id="a" x="0" y="0" width="5" height="5"/>', node: node('rect', { id: 'a', x: '0', y: '0' }, [0]), box: { x: 100, y: 50, width: 5, height: 5 }, parent: translate(100, 50), inherited: {} }] };
  const into = pastePlan(d, clip, offsetsInto(clip.items, placement(clip, 'mine', 10, null), translate(0, 0)), []);
  expect(plan(into).edits).toEqual([
    { op: 'add', parent: [], index: 2, fragment: '<rect id="a-2" x="0" y="0" width="5" height="5"/>' },
    { op: 'set', element: 'a-2', attribute: 'x', value: '100' },
    { op: 'set', element: 'a-2', attribute: 'y', value: '50' },
  ]);
  expect(placement(clip, 'other', 10, null), 'pasting again into the source mimic steps away from it').toEqual({ dx: 10, dy: 10 });
  expect(placement(clip, 'mine', 10, { x: 23, y: 81 }), 'at the pointer, on the grid').toEqual({ dx: -80, dy: 30 });
});

test('snapping takes the nearest edge or centre of another element or the page within the threshold, else the grid, never beyond', () => {
  const rules = { targets: [{ box: { x: 100, y: 0, width: 50, height: 20 }, label: 'tank' }], page: { x: 0, y: 0, width: 640, height: 320 }, grid: 10, threshold: 4 };
  const box = { x: 0, y: 200, width: 20, height: 20 };
  const left = snapMove(box, { dx: 97, dy: 3 }, rules);
  expect([left.dx, left.dy]).toEqual([100, 0]);
  expect(left.guides.map((g) => g.label)).toEqual(['left · tank']);
  expect(snapMove(box, { dx: 113, dy: 0 }, rules).dx, 'a centre aligns to a centre').toBe(115);
  expect(snapMove(box, { dx: 57, dy: 0 }, rules).dx, 'the grid when no guide is near').toBe(60);
  expect(snapMove(box, { dx: 55, dy: 0 }, rules).dx, 'never pulled farther than the threshold').toBe(55);
  expect(snapMove(box, { dx: 97, dy: 3 }, { ...rules, grid: null }, 'y').dy, 'a fixed axis is not snapped').toBe(3);
});

test('align moves to the reference stated in the UI: the page for one element, the selection’s box for several; distribute evens the gaps', () => {
  const page = { x: 0, y: 0, width: 640, height: 320 };
  const a = { x: 10, y: 10, width: 20, height: 20 };
  const b = { x: 100, y: 50, width: 40, height: 10 };
  expect(referenceOf([a], page)).toEqual({ box: page, name: 'page' });
  expect(referenceOf([a, b], page).name).toBe('selection');
  expect(alignOffsets([a], 'right', page)).toEqual([{ dx: 610, dy: 0 }]);
  expect(alignOffsets([a, b], 'top', referenceOf([a, b], page).box)).toEqual([
    { dx: 0, dy: 0 },
    { dx: 0, dy: -40 },
  ]);
  expect(alignOffsets([a, b], 'centre', referenceOf([a, b], page).box)).toEqual([
    { dx: 55, dy: 0 },
    { dx: -45, dy: 0 },
  ]);
  const c = { x: 300, y: 0, width: 10, height: 10 };
  expect(distributeOffsets([c, a, b], 'x')).toEqual([
    { dx: 0, dy: 0 },
    { dx: 0, dy: 0 },
    { dx: 45, dy: 0 },
  ]);
  expect(distributeOffsets([a, b], 'x'), 'two elements are not distributed').toEqual([
    { dx: 0, dy: 0 },
    { dx: 0, dy: 0 },
  ]);
});

test('a resize box follows the handle, keeps proportion with Shift, grows from the centre with Alt, and never flips', () => {
  const from = { x: 0, y: 0, width: 100, height: 50 };
  const plain = { proportional: false, fromCentre: false, min: 1 };
  expect(resizedBox(from, 'se', { x: 120, y: 80 }, plain)).toEqual({ x: 0, y: 0, width: 120, height: 80 });
  expect(resizedBox(from, 'w', { x: 30, y: 999 }, plain)).toEqual({ x: 30, y: 0, width: 70, height: 50 });
  expect(resizedBox(from, 'w', { x: 500, y: 0 }, plain)).toEqual({ x: 99, y: 0, width: 1, height: 50 });
  expect(resizedBox(from, 'se', { x: 200, y: 60 }, { ...plain, proportional: true })).toEqual({ x: 0, y: 0, width: 200, height: 100 });
  expect(resizedBox(from, 'n', { x: 0, y: -50 }, { ...plain, proportional: true })).toEqual({ x: -50, y: -50, width: 200, height: 100 });
  expect(resizedBox(from, 'e', { x: 110, y: 0 }, { ...plain, fromCentre: true })).toEqual({ x: -10, y: 0, width: 120, height: 50 });
});

test('a resize writes each kind’s own size attributes through a non-uniform scale and nested translated groups, and explains the rest', () => {
  const nested = multiply(translate(100, 50), multiply(translate(10, 0), { a: 2, b: 0, c: 0, d: 0.5, e: 0, f: 0 }));
  const rect = node('rect', { x: '5', y: '20', width: '10', height: '40', 'data-iron-fill': 'vertical' });
  const root = { x: 120, y: 60, width: 20, height: 20 };
  expect(scaleEdits(rect, nested, root, { x: 120, y: 60, width: 40, height: 30 }).map((e) => e.op === 'set' && `${e.attribute}=${e.value}`)).toEqual(['width=20', 'height=60']);
  const circle = node('circle', { cx: '0', cy: '0', r: '10' });
  expect(scaleEdits(circle, translate(50, 50), { x: 40, y: 40, width: 20, height: 20 }, { x: 40, y: 40, width: 40, height: 40 }).map((e) => e.op === 'set' && `${e.attribute}=${e.value}`)).toEqual([
    'cx=10',
    'cy=10',
    'r=20',
  ]);
  const line = node('line', { x1: '0', y1: '0', x2: '10', y2: '0' });
  expect(scaleEdits(line, translate(0, 0), { x: 0, y: 0, width: 10, height: 0 }, { x: 0, y: 0, width: 30, height: 0 }).map((e) => e.op === 'set' && `${e.attribute}=${e.value}`)).toEqual(['x2=30']);
  expect(cannotResize(node('text', { x: '1' }), translate(0, 0))).toContain('font-size');
  expect(cannotResize(node('g', {}), translate(0, 0))).toContain('scale()');
  expect(cannotResize(node('path', { d: 'M0 0' }), translate(0, 0))).toContain('points');
  expect(cannotResize(node('rect', { x: '0', y: '0', width: '50%', height: '4' }), translate(0, 0))).toContain('"50%"');
  expect(cannotResize(node('rect', { width: '5', height: '4' }), { a: 0, b: 1, c: -1, d: 0, e: 0, f: 0 })).toContain('rotated');
  expect(cannotResize(node('ellipse', { rx: '5', ry: '4' }), translate(3, 3))).toBeNull();
  expect(cannotResize(node('rect', { x: '0', y: '0', width: '-5', height: '4' }), translate(0, 0)), 'a stored negative size is never resized into another').toContain('-5');
  expect(cannotResize(node('circle', { r: '0' }), translate(0, 0))).toContain('above 0');
});

test('zoom keeps the point under the pointer fixed, fits the page with a margin, steps through readable levels, and reveals a box', () => {
  const page = { x: 0, y: 0, width: 640, height: 320 };
  const room = { width: 800, height: 600 };
  const fit = fitView(room, page);
  expect(fit.scale).toBeCloseTo(752 / 640);
  const at = { x: 300, y: 200 };
  const before = toPage(fit, page, at);
  const after = zoomAt(fit, 4, at);
  const back = toPage(after, page, at);
  expect(back.x).toBeCloseTo(before.x, 0);
  expect(back.y).toBeCloseTo(before.y, 0);
  expect(toStage(after, page, toPage(after, page, { x: 10, y: 20 }))).toEqual({ x: 10, y: 20 });
  expect(stepScale(1, 1)).toBe(1.5);
  expect(stepScale(1.18, -1)).toBe(1);
  expect(stepScale(16, 1)).toBe(16);
  const far = revealed({ scale: 2, x: 0, y: 0 }, room, page, { x: 600, y: 10, width: 10, height: 10 });
  expect(far.x).toBe(800 - 24 - 1220);
});

test('keys resolve to actions only where the page can take them: never while typing, Home and End only on the page', () => {
  const k = (key: string, more: Partial<KeyboardEvent> = {}) => ({ key, code: '', ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, ...more });
  expect(actionFor(k('d', { ctrlKey: true }), { typing: false, region: 'page' })).toBe('duplicate');
  expect(actionFor(k('G', { ctrlKey: true, shiftKey: true }), { typing: false, region: 'page' })).toBe('ungroup');
  expect(actionFor(k('g', { metaKey: true }), { typing: false, region: 'tree' })).toBe('group');
  expect(actionFor(k('Home'), { typing: false, region: 'page' })).toBe('front');
  expect(actionFor(k('Home'), { typing: false, region: 'tree' })).toBeNull();
  expect(actionFor(k('!', { code: 'Digit1', shiftKey: true }), { typing: false, region: null })).toBe('zoom-fit');
  expect(actionFor(k('+', { shiftKey: true }), { typing: false, region: 'page' })).toBe('zoom-in');
  expect(actionFor(k('Delete'), { typing: true, region: 'inspector' })).toBeNull();
  expect(actionFor(k('H', { shiftKey: true }), { typing: false, region: 'tree' }), 'a bare letter is not taken with Shift').toBeNull();
  expect(actionFor(k('ArrowLeft', { altKey: true }), { typing: false, region: 'page' })).toBeNull();
});

test('a tree row names no invented thing: the id, else the binding, else what the element is', () => {
  const d = doc(PUMP_STATION).root;
  expect(rowText(d.children[1])).toEqual({ primary: '120 × 200', secondary: '', bound: false });
  expect(rowText(d.children[7])).toEqual({ primary: '#pump_1', secondary: '2 children', bound: false });
  expect(rowText(d.children[7].children[0])).toEqual({ primary: 'pump_1.running', secondary: 'state', bound: true });
  expect(rowText(d.children[13])).toEqual({ primary: 'pump_1.run', secondary: '= true', bound: true });
  expect(rowText({ ...d.children[3], text: 'Tank' }).primary).toBe('“Tank”');
  expect(rowText(node('rect', { id: 'tank', width: '1', height: '2' })).primary).toBe('#tank');
  expect(rowText(node('path', { d: 'M160 220 H230' })).primary).toBe('line x 160 → 230');
});

test('the source scanner always ends: unquoted and unterminated values, a stray slash, and a DOCTYPE with an internal subset', () => {
  for (const text of ['<svg><rect x=1 y=2/></svg>', '<svg><rect x="1/></svg>', "<svg><rect x='1 / ></svg>", '<svg><rect / / x="1"/></svg>', '<svg <<<', '<svg><g a=></g></svg>', '<svg><g =="1"></g></svg>']) {
    expect(() => sourceTree(text), text).not.toThrow();
  }
  expect(sourceTree('<svg><rect x=1 y=2/></svg>')?.children[0].attributes.map((a) => a.name)).toEqual(['x', 'y']);
  const open = '<svg><rect x="1/></svg>';
  const value = sourceTree(open)?.children[0]?.attributes[0]?.value;
  expect(value && open.slice(value.start, value.end), 'an unterminated value runs to the end, it never rewinds').toBe('1/></svg>');
  const doctype = '<!DOCTYPE svg [ <!ENTITY a "<g>"> <!ELEMENT x ANY> ]><svg><rect/></svg>';
  expect(sourceTree(doctype)?.name).toBe('svg');
  expect(sourceTree(doctype)?.children.map((c) => c.name)).toEqual(['rect']);
});

for (const [shape, text] of SHAPES) {
  test(`every structural operation undoes byte for byte, and its predicted result is what applying it gives: ${shape}`, () => {
    const checked: string[] = [];
    for (const [name, planned] of operations(doc(text))) {
      if ('refused' in planned) continue;
      const done = replayed(text, planned.edits);
      expect(done, `${name} applies`).not.toBeNull();
      expect(done, `${name} predicts its result`).toBe(planned.expect);
      expect(replayed(done as string, planned.undo), `${name} undoes`).toBe(text);
      expect(replayed(replayed(done as string, planned.undo) as string, planned.edits), `${name} redoes`).toBe(done);
      checked.push(name);
    }
    expect(checked.length).toBeGreaterThan(40);
  });
}

test('paste goes into the selection’s parent, keeps the paint it inherited, and brings the definitions it refers to, or refuses a dangling reference', () => {
  const from = doc('<svg xmlns="http://www.w3.org/2000/svg" font-size="14">\n  <defs>\n    <linearGradient id="shine" href="#base"/>\n    <linearGradient id="base"/>\n  </defs>\n  <g fill="#ff0000"><rect id="r" x="1" y="1" width="2" height="2" stroke="url(#shine)"/></g>\n</svg>\n');
  const fragment = '<rect id="r" x="1" y="1" width="2" height="2" stroke="url(#shine)"/>';
  const found = definitions(from, [fragment]);
  expect(found.missing).toEqual([]);
  expect(Object.keys(found.defs), 'a definition’s own references come along').toEqual(['shine', 'base']);
  const item = { fragment, node: from.root.children[1].children[0], box: { x: 1, y: 1, width: 2, height: 2 }, parent: translate(0, 0), inherited: inheritedAt(from.root, [1]) };
  expect(item.inherited).toEqual({ fill: '#ff0000', 'font-size': '14' });
  const text = '<svg xmlns="http://www.w3.org/2000/svg">\n  <title>t</title>\n  <g id="box" transform="translate(50 0)">\n    <circle cx="0" cy="0" r="1"/>\n  </g>\n</svg>\n';
  const into = doc(text);
  const p = plan(pastePlan(into, { mimic: 'other', pastes: 0, items: [item], ...found }, offsetsInto([item], { dx: 0, dy: 0 }, translate(50, 0)), [1]));
  expect(p.edits[0]).toEqual({ op: 'add', parent: [], index: 1, fragment: '<defs><linearGradient id="shine" href="#base"/><linearGradient id="base"/></defs>' });
  expect(p.edits[1]).toMatchObject({ op: 'add', parent: [2], index: 1, fragment });
  expect(p.edits.slice(2).map((e) => e.op === 'set' && 'attribute' in e && `${e.attribute}=${e.value}`), 'a font is carried only to what draws text').toEqual(['fill=#ff0000', 'x=-49']);
  const label = { ...item, fragment: '<text x="1" y="1">L</text>', node: { ...item.node, name: 'text', attributes: { x: '1', y: '1' } } };
  const text1 = plan(pastePlan(into, { mimic: 'other', pastes: 0, items: [label], defs: {}, missing: [] }, [{ dx: 0, dy: 0 }], []));
  expect(text1.edits.slice(1).map((e) => e.op === 'set' && 'attribute' in e && e.attribute)).toEqual(['fill', 'font-size']);
  expect(p.select).toEqual([[2, 1]]);
  expect(roundTrip(text, p)).toBe(text);
  const dangling = definitions(from, ['<rect fill="url(#nowhere)"/>']);
  expect(dangling.missing).toEqual(['nowhere']);
  const refused = pastePlan(into, { mimic: 'other', pastes: 0, items: [{ ...item, fragment: '<rect fill="url(#nowhere)"/>' }], ...dangling }, [{ dx: 0, dy: 0 }], []);
  expect('refused' in refused && refused.refused).toContain('#nowhere');
});

test('a colour is not a reference: only url(#…) and an href of #id name another element', () => {
  expect(withIds('<rect id="f00" fill="#f00" stroke="url(#f00)"/>', new Map([['f00', 'f00-2']]))).toBe('<rect id="f00-2" fill="#f00" stroke="url(#f00-2)"/>');
  const d = doc('<svg xmlns="http://www.w3.org/2000/svg"><rect fill="#f4f5f7"/><use href="#x"/><g id="x"/></svg>');
  expect(definitions(d, ['<rect fill="#f4f5f7"/>']).missing).toEqual([]);
  expect(Object.keys(definitions(d, ['<use href="#x"/>']).defs)).toEqual(['x']);
});

test('the text mirror sees only space, tab, CR, and LF as whitespace, and counts skip in code points', () => {
  const nbsp = '<svg>\n\u00a0 <rect id="n"/>\n</svg>\n';
  const kept = replayed(nbsp, [{ op: 'remove', element: 'n' }]);
  expect(kept, 'a no-break space keeps the line, as the server does').toBe('<svg>\n\u00a0 \n</svg>\n');
  const astral = '<svg><text id="t">a🔧b <tspan id="s">x</tspan></text></svg>';
  const p = plan(deletePlan(doc(astral), [[0, 0]]));
  expect(p.undo[0], 'four scalar values, where UTF-16 would count five').toMatchObject({ op: 'add', exact: { skip: 4 } });
  expect(roundTrip(astral, p)).toBe(astral);
  expect(undoBetween('<svg><g><a/></g><b/></svg>', '<svg><g><a x="1"/></g><b/></svg>')).toEqual([
    { op: 'remove', element: [0, 0] },
    { op: 'add', parent: [0], index: 0, fragment: '<a/>', exact: { skip: 0, before: '', after: '' } },
  ]);
  expect(undoBetween('<svg><a/></svg>', '<svg><a/> </svg>'), 'a change outside every element cannot be undone by element').toBeNull();
});
