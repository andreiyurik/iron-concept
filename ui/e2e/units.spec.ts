import { expect, test } from '@playwright/test';
import { feedbackText, shown } from '../src/lib/command';
import { axisTime, compareNames, formatLimit, formatValue, humanize, inOrder, mostUrgent, outstanding, tagLabel, titled } from '../src/lib/display';
import { FrameBatch } from '../src/lib/frame';
import { bucketPoints, itemPoints } from '../src/lib/history';
import { type Binding, geometryOf, look, paint, type Surface } from '../src/lib/mimic';
import { align } from '../src/lib/trend';
import type { CommandDefinition, TagInfo, TagState } from '../src/lib/types';
import { alarmOf } from './inject';
import { TAGS } from './shapes';

test('REQ-VIS-020: names come from the path, acronyms and letter-digit codes are capitals', () => {
  expect(tagLabel('zone_1.co2')).toBe('CO2');
  expect(tagLabel('zone_1.vpd')).toBe('VPD');
  expect(tagLabel('site.water_tank_level')).toBe('Water tank level');
  expect(humanize('zone_1')).toBe('Zone 1');
  expect(tagLabel('boiler.feed_ph')).toBe('Feed PH');
});

test('REQ-VIS-055: names are listed in counting order, and a title that repeats the name is no title', () => {
  const names = ['pump_10', 'pump_2.x', 'pump_1.t10', 'station', 'pump_1.t2', 'pump', 'pump_11'];
  expect(inOrder(names, (name) => name)).toEqual(['pump', 'pump_1.t2', 'pump_1.t10', 'pump_2.x', 'pump_10', 'pump_11', 'station']);
  expect(compareNames('pump_1', 'pump_1.t2')).toBeLessThan(0);
  expect(inOrder(['pump_1.b', 'pump_01.c', 'pump_1.a', 'pump_01.d'], (name) => name)).toEqual(['pump_01.c', 'pump_01.d', 'pump_1.a', 'pump_1.b']);
  expect(titled('pump_1', 'pump_1')).toBe('Pump 1');
  expect(titled('pump_1', null)).toBe('Pump 1');
  expect(titled('pump_1', 'North pump')).toBe('North pump');
});

test('REQ-VIS-018: a bad sample or a gap breaks the line, a good sample holds until the next', () => {
  const points = itemPoints([
    { kind: 'value', ts: 1000, value: 10, quality: 'GOOD', clock_suspect: false, carried: false },
    { kind: 'value', ts: 2000, value: 99, quality: 'BAD', clock_suspect: false, carried: false },
    { kind: 'value', ts: 3000, value: 12, quality: 'GOOD', clock_suspect: false, carried: false },
    { kind: 'gap', from: 4000, to: 5000 },
    { kind: 'value', ts: 5000, value: 14, quality: 'GOOD', clock_suspect: false, carried: false },
  ]);
  const [xs, ys] = align([points], 1000, 6000);
  expect(xs).toEqual([1, 2, 3, 4, 5, 6]);
  expect(ys).toEqual([10, null, 12, null, 14, 14]);
});

test('REQ-VIS-018: pens with different sample times share one time axis and hold their last value', () => {
  const [xs, a, b] = align(
    [
      [{ ts: 1500, value: 1 }],
      [
        { ts: 500, value: 7 },
        { ts: 2500, value: 8 },
      ],
    ],
    1000,
    3000,
  );
  expect(xs).toEqual([1, 1.5, 2.5, 3]);
  expect(a).toEqual([null, 1, 1, 1]);
  expect(b).toEqual([7, 7, 8, 8]);
});

test('REQ-VIS-018: a rollup bucket of bad quality is a gap, not its average', () => {
  expect(
    bucketPoints([
      { start: 0, avg: 5, quality: 'GOOD' },
      { start: 60_000, avg: 6, quality: 'BAD' },
      { start: 120_000, avg: null, quality: 'UNCERTAIN' },
    ]),
  ).toEqual([
    { ts: 0, value: 5, quality: 'GOOD' },
    { ts: 60_000, value: null, quality: 'BAD' },
    { ts: 120_000, value: null, quality: 'UNCERTAIN' },
  ]);
});

test('REQ-VIS-015: the banner shows unacknowledged before acknowledged, then the higher priority, then the newest', () => {
  const older = { ...alarmOf('a.b', 'one', 2, true), since: 1000 };
  const newer = { ...alarmOf('a.b', 'two', 2, true), since: 2000 };
  const critical = { ...alarmOf('a.b', 'three', 1, false), since: 500 };
  expect(mostUrgent([critical, older, newer])?.alarm).toBe('two');
  expect(mostUrgent([older, critical])?.alarm).toBe('one');
  expect(mostUrgent([])).toBeNull();
  const quiet = { ...alarmOf('a.b', 'four', 3, false), state: 'NORMAL' as const, active: false };
  expect(outstanding([quiet, older])).toEqual([older]);
});

function binding(overrides: Partial<Binding>): Binding {
  return {
    tag: 'a.b',
    quality: null,
    besideValue: false,
    text: false,
    format: null,
    classes: { true: [], false: [] },
    animation: { true: null, false: null },
    visible: { true: false, false: false },
    fill: null,
    colors: null,
    command: null,
    original: { fill: null, geometry: {} },
    ...overrides,
  };
}

const good = (value: number | boolean) => ({ value, quality: 'GOOD' as const, ts: 1, clock_suspect: false });

test('REQ-VIS-013: a change is flushed by the first frame after it, together with the others of that frame, the last state of each tag winning', () => {
  const frames: (() => void)[] = [];
  const flushed: Map<string, number>[] = [];
  const batch = new FrameBatch<string, number>((changes) => flushed.push(changes), (run) => frames.push(run));
  batch.queue('a', 1);
  batch.queue('b', 2);
  batch.queue('a', 3);
  expect(frames).toHaveLength(1);
  expect(flushed).toEqual([]);
  frames[0]();
  expect(flushed).toEqual([new Map([['a', 3], ['b', 2]])]);
  batch.queue('a', 4);
  expect(frames).toHaveLength(2);
  frames[1]();
  expect(flushed[1]).toEqual(new Map([['a', 4]]));
  batch.queue('b', 5);
  batch.close();
  frames[2]();
  expect(flushed).toHaveLength(2);
});

test('REQ-VIS-043: a reading has its tag\'s decimals on a card and in a mimic, and a limit or a sent value is never rounded', () => {
  const tag = { ...TAGS[1], decimals: 1 };
  expect(formatValue(good(25.583), tag)).toBe('25.6');
  expect(formatValue(good(25), tag)).toBe('25.0');
  expect(formatValue(good(-0.04), tag)).toBe('0.0');
  expect(formatValue(good(25.583), undefined)).toBe('25.58');
  expect(look(binding({ text: true }), good(25.583), tag).text).toBe('25.6');
  expect(look(binding({ text: true, format: '%.0f %%' }), good(25.583), tag).text).toBe('26 %');
  expect(formatLimit(28.125, tag)).toBe('28.125 bar');
  expect(shown(40.12345, '%')).toBe('40.12345 %');
  expect(Number(shown(1e-7, null))).toBe(1e-7);
  expect(shown(1200, 'rpm')).toBe('1,200 rpm');
});

test('REQ-VIS-043: a reading never shows an alarm limit it does not have', () => {
  const alarms = [{ name: 'high', priority: 2, message: '', limit: 80 }, { name: 'low', priority: 2, message: '', limit: 0 }];
  const tag = { ...TAGS[1], decimals: 1, alarms };
  expect(formatValue(good(80.04), tag)).toBe('80.04');
  expect(formatValue(good(79.996), tag)).toBe('79.996');
  expect(formatValue(good(80.0000004), tag)).toBe('80.0000004');
  expect(formatValue(good(80), tag)).toBe('80.0');
  expect(formatValue(good(-0.04), tag)).toBe('-0.04');
  expect(formatValue(good(81.04), tag)).toBe('81.0');
  expect(look(binding({ text: true }), good(80.04), tag).text).toBe('80.04');
});

test('REQ-VIS-042: the feedback of a command names a quality other than GOOD, and a missing value', () => {
  const def = { feedback_tag: TAGS[1].path, unit: 'bar' } as CommandDefinition;
  const tags = new Map([[TAGS[1].path, TAGS[1]]]);
  const now = (state: TagState | null) => feedbackText(def, { [TAGS[1].path]: state }, tags);
  expect(now(good(2))).toBe('2.0 bar');
  expect(now({ ...good(2), quality: 'UNCERTAIN' })).toBe('2.0 bar UNCERTAIN');
  expect(now({ ...good(2), quality: 'BAD' })).toBe('BAD');
  expect(now(null)).toBe('UNKNOWN');
  expect(now(good(true))).toBe('On');
});

test('REQ-VIS-053: a mimic writes SIMULATED for the UNCERTAIN of an invented value, and a value that is only not current does not', () => {
  const text = binding({ text: true, format: '%.1f bar' });
  const invented = { simulated: true } as TagInfo;
  const uncertain = { ...good(2.345), quality: 'UNCERTAIN' as const };
  expect(look(text, uncertain, invented).text).toBe('2.3 bar SIMULATED');
  expect(look(text, { ...uncertain, last_known: true }, invented).text).toBe('2.3 bar UNCERTAIN');
  expect(look(text, good(2.345), invented).text).toBe('2.3 bar');
});

test('REQ-VIS-052: a trend axis names the day where it is not today', () => {
  const now = new Date(2026, 11, 23, 1, 0).getTime();
  const hour = 3_600_000;
  expect(axisTime(now - 2 * hour, null, now)).toBe('23:00\n2026-12-22');
  expect(axisTime(now - 1.5 * hour, now - 2 * hour, now)).toBe('23:30');
  expect(axisTime(now, now - 1.5 * hour, now)).toBe('01:00');
});

test('REQ-VIS-013: a quality text beside a value says every quality but the SIMULATED the value already says', () => {
  const beside = binding({ tag: null, quality: 'a.b', text: true, besideValue: true });
  const invented = { simulated: true } as TagInfo;
  const uncertain = { ...good(1), quality: 'UNCERTAIN' as const };
  const said = [look(beside, null), look(beside, { ...good(1), quality: 'BAD' }), look(beside, uncertain), look(beside, uncertain, invented), look(beside, good(1))];
  expect(said.map((l) => l.text)).toEqual(['NO VALUE', 'BAD', 'UNCERTAIN', '', '']);
});

test('REQ-VIS-013: a BAD or missing value is named and resets fill, size, and classes; UNCERTAIN names its quality', () => {
  const text = binding({ text: true, format: '%.1f bar' });
  expect(look(text, good(2.345)).text).toBe('2.3 bar');
  expect(look(text, { ...good(2.345), quality: 'UNCERTAIN' }).text).toBe('2.3 bar UNCERTAIN');
  expect(look(text, { ...good(2.345), quality: 'BAD' }).text).toBe('BAD');
  expect(look(text, null)).toMatchObject({ text: 'NO VALUE', quality: 'UNKNOWN' });
  const tank = binding({
    fill: { direction: 'vertical', min: 0, max: 100, origin: 10, extent: 200 },
    colors: [{ at: 0, rgb: [0, 0, 0] }, { at: 100, rgb: [255, 255, 255] }],
    original: { fill: null, geometry: { x: '0', y: '10', width: '5', height: '200' } },
  });
  expect(look(tank, good(25))).toMatchObject({ fill: 'rgb(64, 64, 64)', geometry: { y: '160', height: '50' } });
  expect(look(tank, { ...good(25), quality: 'BAD' })).toMatchObject({ quality: 'BAD', fill: '', geometry: { y: '10', height: '200' } });
  const pump = binding({ classes: { true: ['state-on'], false: ['state-off'] }, animation: { true: 'spin', false: null } });
  expect(look(pump, good(true)).classes).toEqual({ 'state-on': true, 'iron-animate-spin': true, 'state-off': false });
  expect(look(pump, null).classes).toEqual({ 'state-on': false, 'iron-animate-spin': false, 'state-off': false });
  expect(look(binding({ tag: null, quality: 'a.b', text: true }), good(1)).text).toBe('');
});

function recording(): { surface: Surface; writes: string[] } {
  const writes: string[] = [];
  const surface: Surface = {
    set textContent(text: string | null) {
      writes.push(`text ${text}`);
    },
    get textContent() {
      return null;
    },
    firstChild: null,
    lastChild: null,
    setAttribute: (name, value) => writes.push(`${name}=${value}`),
    classList: { toggle: (name, on) => (writes.push(`${on ? '+' : '-'}${name}`), on) },
    style: {
      set display(value: string) {
        writes.push(`display ${value}`);
      },
      get display() {
        return '';
      },
      setProperty: (name, value) => writes.push(`${name}: ${value}`),
      removeProperty: (name) => (writes.push(`no ${name}`), ''),
    },
  };
  return { surface, writes };
}

test('a patch writes only what differs from what the element already shows', () => {
  const { surface, writes } = recording();
  const swatch = binding({ text: false, colors: [{ at: 0, rgb: [0, 0, 0] }, { at: 10, rgb: [10, 10, 10] }] });
  const first = look(swatch, good(5));
  paint(surface, null, first);
  expect(writes).toEqual(['data-quality=GOOD', 'fill: rgb(5, 5, 5)']);
  writes.length = 0;
  paint(surface, first, look(swatch, good(5)));
  expect(writes).toEqual([]);
  paint(surface, first, look(swatch, good(7)));
  expect(writes).toEqual(['fill: rgb(7, 7, 7)']);
});

test('REQ-VIS-013: a quality change with an unchanged value is written, in the attribute and in the text', () => {
  const { surface, writes } = recording();
  const reading = binding({ text: true, format: '%.0f' });
  const shown = look(reading, good(5));
  paint(surface, null, shown);
  writes.length = 0;
  paint(surface, shown, look(reading, { ...good(5), quality: 'UNCERTAIN' }));
  expect(writes).toEqual(['data-quality=UNCERTAIN', 'text 5 UNCERTAIN']);
});

test('a fill writes only the size attributes its rect has', () => {
  const attributes: Record<string, string> = { x: '4', width: '20' };
  const original = geometryOf({ getAttribute: (name: string) => attributes[name] ?? null });
  expect(original).toEqual({ x: '4', width: '20' });
  const bar = binding({ fill: { direction: 'horizontal', min: 0, max: 10, origin: 4, extent: 20 }, original: { fill: null, geometry: original } });
  const { surface, writes } = recording();
  paint(surface, null, look(bar, good(5)));
  expect(writes).toEqual(['data-quality=GOOD', 'x=4', 'width=10']);
});
