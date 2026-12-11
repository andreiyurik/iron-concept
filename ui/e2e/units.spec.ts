import { expect, test } from '@playwright/test';
import { humanize, mostUrgent, outstanding, tagLabel } from '../src/lib/display';
import { bucketPoints, itemPoints } from '../src/lib/history';
import { align } from '../src/lib/trend';
import { alarmOf } from './inject';

test('REQ-VIS-013: names come from the path, acronyms and letter-digit codes are capitals', () => {
  expect(tagLabel('zone_1.co2')).toBe('CO2');
  expect(tagLabel('zone_1.vpd')).toBe('VPD');
  expect(tagLabel('site.water_tank_level')).toBe('Water tank level');
  expect(humanize('zone_1')).toBe('Zone 1');
  expect(tagLabel('boiler.feed_ph')).toBe('Feed PH');
});

test('REQ-VIS-011: a bad sample or a gap breaks the line, a good sample holds until the next', () => {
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

test('REQ-VIS-011: pens with different sample times share one time axis and hold their last value', () => {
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

test('REQ-VIS-011: a rollup bucket of bad quality is a gap, not its average', () => {
  expect(
    bucketPoints([
      { start: 0, avg: 5, quality: 'GOOD' },
      { start: 60_000, avg: 6, quality: 'BAD' },
      { start: 120_000, avg: null, quality: 'UNCERTAIN' },
    ]),
  ).toEqual([
    { ts: 0, value: 5 },
    { ts: 60_000, value: null },
    { ts: 120_000, value: null },
  ]);
});

test('REQ-VIS-008: the banner shows unacknowledged before acknowledged, then the higher priority, then the newest', () => {
  const older = { ...alarmOf('a.b', 'one', 2, true), since: 1000 };
  const newer = { ...alarmOf('a.b', 'two', 2, true), since: 2000 };
  const critical = { ...alarmOf('a.b', 'three', 1, false), since: 500 };
  expect(mostUrgent([critical, older, newer])?.alarm).toBe('two');
  expect(mostUrgent([older, critical])?.alarm).toBe('one');
  expect(mostUrgent([])).toBeNull();
  const quiet = { ...alarmOf('a.b', 'four', 3, false), state: 'NORMAL' as const, active: false };
  expect(outstanding([quiet, older])).toEqual([older]);
});
