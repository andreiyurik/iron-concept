import { expect, test } from '@playwright/test';
import { additionChanges, changeEdits, commandValueProblem, companionProblem, offered, removalChanges, TAG, unbindChanges, visibleChanges, type Change } from '../src/lib/editor/bindings';
import { commandButton, idFor, layoutOf, shapeElement, snapped, tagElement } from '../src/lib/editor/create';
import { lineDiff } from '../src/lib/editor/diff';
import { exactPlan } from '../src/lib/editor/exactplan';
import { buildFormat, defaultFormat, formatProblem, parseFormat, preview, type FormatParts } from '../src/lib/editor/format';
import type { Node } from '../src/lib/editor/model';
import { nameProblem, sideProblem, suggestedName } from '../src/lib/editor/newmimic';
import { describePath } from '../src/lib/editor/paths';
import { pastTense } from '../src/lib/editor/steps';
import { defaultStops, gradient, parseStops, stopProblem, stopsText, withStop } from '../src/lib/editor/stops';
import type { Plan, Planned } from '../src/lib/editor/structure';
import { replayed } from '../src/lib/editor/textedits';
import { bindingOperations, doc, PUMP_STATION, RUN, SHAPES, TAGS, tree } from './shapes';

function plan(planned: Planned): Plan {
  if ('refused' in planned) throw new Error(planned.refused);
  return planned;
}

const node = (name: string, attributes: Record<string, string>, path = [1]): Node => ({ name, attributes, children: [], path, text: '' });

function applied(n: Node, changes: Change[]): Record<string, string> {
  const out = { ...n.attributes };
  for (const edit of changeEdits([n], changes)) {
    if (edit.op === 'set') out[edit.attribute] = edit.value;
    else delete out[edit.attribute];
  }
  return out;
}

test('the format builder and the printf text round-trip: what the builder writes it reads back, and what it reads it writes back unchanged', () => {
  const parts: FormatParts[] = [
    { prefix: '', decimals: 1, suffix: ' bar' },
    { prefix: 'P ', decimals: 'whole', suffix: '' },
    { prefix: '', decimals: 0, suffix: ' %' },
    { prefix: '≈ ', decimals: 4, suffix: ' m³/h' },
    { prefix: '100% ', decimals: 2, suffix: '%' },
  ];
  for (const p of parts) expect(parseFormat(buildFormat(p))).toEqual(p);
  for (const text of ['%.1f bar', '%d rpm', '%.0f %%', 'level %.2f m³/h', '%%%.3f%%']) expect(buildFormat(parseFormat(text) as FormatParts)).toBe(text);
  expect(buildFormat({ prefix: '', decimals: 0, suffix: ' %' })).toBe('%.0f %%');
  for (const custom of ['%5.2f', '%s', '%+d', '%-8d rpm', '%f', '%05.1f']) expect(parseFormat(custom), `${custom} is left to its text`).toBeNull();
});

test('REQ-VIS-010: the editor checks a format as the validator does: exactly one %d, %f, or %s; %% is a percent sign', () => {
  for (const good of ['%.1f °C', '%d', '%5.2f%%', 'level %s', '%-8d rpm', '%05.1f']) expect(formatProblem(good), good).toBeNull();
  for (const bad of ['no conversion', '%d and %d', '%', '%x', '%.f', '100%', '%5']) expect(formatProblem(bad), bad).not.toBeNull();
  expect(defaultFormat(TAGS[1])).toBe('%.2f bar');
  expect(defaultFormat(TAGS[2]), 'a whole-number type has no decimals').toBe('%d m³/h');
  expect(defaultFormat(TAGS[0])).toBe('%s');
  expect(preview('%.2f bar', 0.5)).toBe('0.50 bar');
  expect(preview('%.2f bar %d', 0.5), 'a format the validator refuses shows no preview').toBeNull();
});

test('a colour map needs two or more stops of #rrggbb with values ascending, and reads back as it was written', () => {
  const text = '0:#2563eb 50.5:#16a34a 100:#dc2626';
  expect(stopsText(parseStops(text) ?? [])).toBe(text);
  expect(stopProblem(parseStops(text) ?? [])).toBeNull();
  expect(stopProblem([{ at: 0, color: '#2563eb' }])).toContain('two stops');
  expect(stopProblem([{ at: 50, color: '#2563eb' }, { at: 50, color: '#dc2626' }])).toContain('ascend');
  expect(stopProblem([{ at: 50, color: '#2563eb' }, { at: 0, color: '#dc2626' }])).toContain('stop 2');
  expect(stopProblem([{ at: 0, color: 'blue' }, { at: 1, color: '#dc2626' }])).toContain('#rrggbb');
  expect(stopProblem([{ at: Number.NaN, color: '#000000' }, { at: 1, color: '#dc2626' }])).toContain('value');
  expect(parseStops('0:blue 1:red')).toBeNull();
  expect(defaultStops([0, 10]).map((s) => s.at)).toEqual([0, 10]);
  const three = withStop(defaultStops([0, 10]));
  expect(three.map((s) => s.at)).toEqual([0, 5, 10]);
  expect(stopProblem(three)).toBeNull();
  expect(gradient(three)).toBe('linear-gradient(to right, #6b7280 0.00%, #dc2626 50.00%, #dc2626 100.00%)');
  expect(gradient([{ at: 1, color: '#000000' }])).toBe('none');
});

test('REQ-VIS-010: no binding change leaves an attribute without its companion: unbinding takes every effect, a fill takes its range, a command its value', () => {
  const elements = [
    node('circle', { 'data-iron-tag': 'pump_1.running', 'data-iron-class-true': 'state-on', 'data-iron-visible-false': '', 'data-iron-animate-true': 'spin' }),
    node('rect', { 'data-iron-tag': 'station.flow', 'data-iron-fill': 'vertical', 'data-iron-range': '[0, 100]', x: '1', y: '1', width: '2', height: '2' }),
    node('text', { 'data-iron-tag': 'station.flow', 'data-iron-format': '%d', 'data-iron-color-map': '0:#000000 1:#ffffff' }),
    node('g', { 'data-iron-command': 'pump_1.run', 'data-iron-command-value': 'true' }),
  ];
  for (const n of elements) {
    expect(companionProblem(applied(n, unbindChanges(n))), `unbinding ${n.name}`).toBeNull();
    for (const effect of ['format', 'class', 'animate', 'visible', 'fill', 'color-map', 'quality', 'command'] as const)
      expect(companionProblem(applied(n, removalChanges(effect))), `removing ${effect} from ${n.name}`).toBeNull();
  }
  expect(applied(elements[0], unbindChanges(elements[0]))).toEqual({});
  expect(Object.keys(applied(elements[1], removalChanges('fill')))).toEqual(['data-iron-tag', 'x', 'y', 'width', 'height']);
  expect(companionProblem({ 'data-iron-fill': 'vertical', 'data-iron-tag': 'a.b' })).toContain('go together');
  expect(companionProblem({ 'data-iron-format': '%d' })).toContain('has no data-iron-tag');
  expect(companionProblem({ 'data-iron-command': 'pump_1.run' })).toContain('go together');
  const fill = additionChanges('fill', TAGS[1], TAGS[1].path);
  expect(fill).toEqual([
    ['data-iron-fill', 'vertical'],
    ['data-iron-range', '[0, 10]'],
  ]);
  expect(additionChanges('fill', { ...TAGS[1], range: null }, TAGS[1].path)[1], 'without a tag range the fill spans 0 to 100').toEqual(['data-iron-range', '[0, 100]']);
});

test('visible rows: shown in both states removes both attributes, one hidden state writes the other, hidden in both is refused', () => {
  const plain = node('circle', { 'data-iron-tag': 'pump_1.running' });
  expect(visibleChanges(plain, 'false', false)).toEqual([
    ['data-iron-visible-false', null],
    ['data-iron-visible-true', ''],
  ]);
  const whileTrue = node('circle', { 'data-iron-tag': 'pump_1.running', 'data-iron-visible-true': '' });
  expect(visibleChanges(whileTrue, 'true', false)).toContain('never shown');
  expect(visibleChanges(whileTrue, 'false', true)).toEqual([
    ['data-iron-visible-true', null],
    ['data-iron-visible-false', null],
  ]);
});

test('only the effects the contract allows for the element and the tag are offered', () => {
  const bool = TAGS[0];
  const number = TAGS[1];
  expect(offered(node('circle', { [TAG]: bool.path }), bool)).toEqual(['class', 'animate', 'visible']);
  expect(offered(node('text', { [TAG]: number.path }), number)).toEqual(['format', 'color-map']);
  expect(offered(node('rect', { [TAG]: number.path, x: '1', y: '1', width: '2', height: '3' }), number)).toEqual(['fill', 'color-map']);
  expect(offered(node('rect', { [TAG]: number.path, x: '1', width: '2', height: '3' }), number), 'a fill needs numeric x, y, width, and height').toEqual(['color-map']);
  expect(offered(node('text', {}), undefined)).toEqual(['quality']);
  expect(offered(node('circle', {}), undefined)).toEqual([]);
});

test('a command value is typed by the command and checked against its limits', () => {
  expect(commandValueProblem(RUN, 'true')).toBeNull();
  expect(commandValueProblem(RUN, '1')).toContain('true or false');
  const setpoint = { ...RUN, command: 'site.vent_setpoint', type: 'float32', limits: [0, 100] as [number, number] };
  expect(commandValueProblem(setpoint, '42.5')).toBeNull();
  expect(commandValueProblem(setpoint, '120')).toContain('0 to 100');
  expect(commandValueProblem(setpoint, 'warm')).toContain('a number');
  expect(commandValueProblem({ ...setpoint, type: 'int16' }, '2.5')).toContain('whole number');
});

test('REQ-VIS-028: a created element’s id is derived from the tag path and made unique', () => {
  const taken = new Set(['pump_1_running']);
  expect(idFor('pump_1.running', taken)).toBe('pump_1_running-2');
  expect(idFor('pump_1.running', taken)).toBe('pump_1_running-3');
  expect(idFor('station.flow', taken)).toBe('station_flow');
  expect(idFor('9.lives', new Set())).toBe('_9_lives');
  expect(snapped({ x: 43, y: 47 }, 10)).toEqual({ x: 40, y: 50 });
  expect(snapped({ x: 43.4, y: 47.6 }, 0)).toEqual({ x: 43, y: 48 });
});

test('a dropped numeric tag becomes one group: its label and its value text, right-aligned on a shared column, in the mimic’s font', () => {
  const layout = layoutOf(doc(PUMP_STATION), 10);
  const made = tagElement(TAGS[1], { x: 40, y: 290 }, layout);
  expect(made.id).toBe('station_discharge_pressure');
  expect(made.fragment).toBe(
    '<g id="station_discharge_pressure">\n    <text x="40" y="305">Discharge pressure</text>\n    <text data-iron-tag="station.discharge_pressure" data-iron-format="%.2f bar" x="320" y="305" text-anchor="end" font-weight="bold">--</text>\n  </g>',
  );
  const next = tagElement(TAGS[2], { x: 40, y: 310 }, layout);
  expect(next.fragment, 'readouts dropped one under another share their right edge').toContain('x="320" y="325" text-anchor="end"');
  const bare = layoutOf(doc('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">\n  <title>t</title>\n</svg>\n'), 10);
  expect(tagElement(TAGS[1], { x: 0, y: 0 }, bare).fragment, 'a new mimic has no font, so the group carries one').toContain('<g id="station_discharge_pressure" font-family="sans-serif" font-size="14">');
});

test('a dropped bool tag becomes a state indicator with state-on and state-off, ink-outlined, with a quality text for REQ-VIS-013', () => {
  const made = tagElement(TAGS[0], { x: 400, y: 270 }, layoutOf(doc(PUMP_STATION), 10));
  const element = tree(made.fragment);
  expect(element.attributes.id).toBe('pump_1_running');
  expect(element.children.map((c) => c.name)).toEqual(['circle', 'text', 'text']);
  expect(element.children[0].attributes).toMatchObject({ 'data-iron-tag': 'pump_1.running', 'data-iron-class-true': 'state-on', 'data-iron-class-false': 'state-off', stroke: 'currentColor' });
  expect(element.children[1].attributes).toEqual({ x: '420', y: '285' });
  expect(element.children[2].attributes).toMatchObject({ 'data-iron-quality': 'pump_1.running', 'text-anchor': 'end' });
  expect(made.fragment).toContain('>Running</text>');
});

test('a dropped command becomes a labelled button painted to read in both themes, as the examples’ buttons are', () => {
  const made = commandButton(RUN, 'true', { x: 360, y: 120 }, layoutOf(doc(PUMP_STATION), 10));
  expect(made.fragment).toBe(
    '<g id="pump_1_run" data-iron-command="pump_1.run" data-iron-command-value="true">\n    <rect x="360" y="120" width="90" height="40" rx="6" fill="#f3f4f6" stroke="currentColor" stroke-width="2"/>\n    <text x="405" y="146" text-anchor="middle" font-weight="bold" fill="#111827">RUN</text>\n  </g>',
  );
  expect(shapeElement('ellipse', { x: 10, y: 20, width: 40, height: 20 }, layoutOf(doc(PUMP_STATION), 10)).fragment).toBe('<ellipse cx="30" cy="30" rx="20" ry="10" fill="none" stroke="currentColor" stroke-width="2"/>');
  expect(shapeElement('line', { x: 0, y: 0, width: 0, height: 0 }, layoutOf(doc(PUMP_STATION), 10), { x: 10, y: 5 }, { x: 30, y: 25 }).fragment).toBe('<line x1="10" y1="5" x2="30" y2="25" stroke="currentColor" stroke-width="2"/>');
});

for (const [shape, text] of SHAPES) {
  test(`every binding, creation, insert, style, and text change undoes byte for byte, and predicts its result: ${shape}`, () => {
    const checked: string[] = [];
    for (const [name, planned] of bindingOperations(doc(text))) {
      if ('refused' in planned) continue;
      if (planned.edits.length === 0) continue;
      const done = replayed(text, planned.edits);
      expect(done, `${name} applies`).not.toBeNull();
      expect(done, `${name} predicts its result`).toBe(planned.expect);
      expect(replayed(done as string, planned.undo), `${name} undoes`).toBe(text);
      checked.push(name);
    }
    expect(checked.length).toBeGreaterThan(60);
  });
}

test('an attribute removed from the middle of a multi-line tag is undone by restoring the element’s own bytes', () => {
  const text = '<svg xmlns="http://www.w3.org/2000/svg">\n  <rect data-iron-tag="station.flow" data-iron-fill="vertical"\n        data-iron-range="[0, 100]" x="1" y="2" width="3" height="4"/>\n</svg>\n';
  const d = doc(text);
  const p = plan(exactPlan(d, 'removal of the fill', changeEdits([d.root.children[0]], removalChanges('fill')), [[0]]));
  expect(p.undo.map((e) => e.op)).toEqual(['remove', 'add']);
  expect(replayed(p.expect as string, p.undo)).toBe(text);
  const set = plan(exactPlan(d, 'range', changeEdits([d.root.children[0]], [['data-iron-range', '[0, 120]']]), [[0]]));
  expect(set.undo, 'a value change is undone by setting the value back').toEqual([{ op: 'set', element: [0], attribute: 'data-iron-range', value: '[0, 100]' }]);
});

test('the session diff shows unchanged context, removed and added lines, numbered on both sides', () => {
  const before = 'a\nb\nc\nd\ne\nf\ng\n';
  const after = 'a\nb\nc\nD\ne\nf\ng\nh\n';
  const diff = lineDiff(before, after, 1);
  expect(diff.added).toBe(2);
  expect(diff.removed).toBe(1);
  expect(diff.hunks.map((h) => h.lines.map((l) => `${l.kind[0]}${l.before ?? '-'}:${l.after ?? '-'} ${l.text}`))).toEqual([
    ['s3:3 c', 'r4:- d', 'a-:4 D', 's5:5 e'],
    ['s7:7 g', 'a-:8 h'],
  ]);
  expect(lineDiff(before, before).hunks).toEqual([]);
  expect(lineDiff('', 'x\n').added).toBe(1);
});

test('each undo step is named in words, in the past tense', () => {
  expect(pastTense('binding of circle #pump_1 to pump_1.running')).toBe('bound circle #pump_1 to pump_1.running');
  expect(pastTense('move of 3 elements')).toBe('moved 3 elements');
  expect(pastTense('removal of the id of rect /1')).toBe('removed the id of rect /1');
  expect(pastTense('creation of value text #station_flow for station.flow')).toBe('created value text #station_flow for station.flow');
  expect(pastTense('alignment left to the selection of 2 elements')).toBe('aligned 2 elements left to the selection');
  expect(pastTense('width of rect /1')).toBe('changed the width of rect /1');
});

test('a new mimic is named by the name grammar and never over an existing one; the first area is the default', () => {
  expect(nameProblem('site', [])).toBeNull();
  expect(nameProblem('', [])).toContain('name');
  expect(nameProblem('Site', [])).toContain('lowercase');
  expect(nameProblem('pump-station', [])).toContain('lowercase');
  expect(nameProblem('site', ['site'])).toContain('already exists');
  expect(suggestedName(['site', 'zone_1'], [])).toBe('site');
  expect(suggestedName(['site'], ['site', 'site_2'])).toBe('site_3');
  expect(suggestedName([], [])).toBe('overview');
});

test('a path row in the element tree describes the path in words', () => {
  expect(describePath('M160 220 H230')).toBe('line x 160 → 230');
  expect(describePath('M10 5 v 40')).toBe('line y 5 → 45');
  expect(describePath('M260 190 L285 220 L260 250')).toBe('2 segments · 25 × 60');
  expect(describePath('M0 0 C 10 10 20 10 30 0')).toBe('curve · 30 × 0');
  expect(describePath('M0 0 Q')).toBe('path');
  expect(describePath(undefined)).toBe('no d');
});

test('REQ-VIS-023: every creation path writes whole numbers on a whole-number grid, odd sizes included', () => {
  const numeric = (fragment: string) => [...fragment.matchAll(/ (?!stroke-width)[a-z-]+="(-?\d+(?:\.\d+)?)"/g)].map((m) => Number(m[1]));
  for (const step of [1, 2, 5, 10, 20, 50]) {
    const layout = layoutOf(doc(PUMP_STATION), step);
    const made = [
      ...TAGS.map((t) => tagElement(t, { x: 40, y: 290 }, layout).fragment),
      commandButton(RUN, 'true', { x: 360, y: 120 }, layout).fragment,
      commandButton({ ...RUN, command: 'pump_1.run_with_a_longer_name' }, 'true', { x: 360, y: 120 }, layout).fragment,
      ...[1, 3, 7, 11, 25, 81].flatMap((w) => [
        shapeElement('ellipse', { x: 10, y: 20, width: w, height: w + 2 }, layout).fragment,
        shapeElement('rect', { x: 10, y: 20, width: w, height: w }, layout).fragment,
      ]),
      shapeElement('text', { x: 10, y: 20, width: 0, height: 0 }, layout).fragment,
      shapeElement('line', { x: 0, y: 0, width: 0, height: 0 }, layout, { x: 10, y: 5 }, { x: 31, y: 26 }).fragment,
    ];
    for (const fragment of made) for (const value of numeric(fragment)) expect(Number.isInteger(value), `${fragment} at step ${step}`).toBe(true);
  }
  expect(shapeElement('ellipse', { x: 10, y: 20, width: 41, height: 21 }, layoutOf(doc(PUMP_STATION), 1)).fragment).toContain('cx="30" cy="30" rx="20" ry="10"');
});

test('a custom page side is a whole number from 1 to the maximum, refused with the reason', () => {
  for (const bad of ['0.0000001', '12.5', '-3', '', '0', ' ', '1e3', '100001', 'abc']) expect(sideProblem(bad), bad).toContain('whole number');
  for (const good of ['1', '640', ' 720 ', '100000']) expect(sideProblem(good), good).toBeNull();
});

test('the session diff trims the common lines first: one edit in 5,000 lines is one hunk, and a huge middle is named, not faked as a rewrite', () => {
  const lines = Array.from({ length: 5000 }, (_, i) => `line ${i}`);
  const edited = [...lines];
  edited[2500] = 'changed';
  const one = lineDiff(lines.join('\n') + '\n', edited.join('\n') + '\n');
  expect([one.added, one.removed, one.hunks.length, one.tooLarge]).toEqual([1, 1, 1, null]);
  const before = ['head', ...Array.from({ length: 3000 }, (_, i) => `old ${i}`), 'tail'].join('\n') + '\n';
  const after = ['head', ...Array.from({ length: 3000 }, (_, i) => `new ${i}`), 'tail'].join('\n') + '\n';
  const huge = lineDiff(before, after);
  expect(huge.tooLarge).toEqual({ firstLine: 2, lastBefore: 3001, lastAfter: 3001 });
  expect(huge.hunks).toEqual([]);
  expect([huge.added, huge.removed]).toEqual([0, 0]);
});
