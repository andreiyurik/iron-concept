import { expect, type Page, test } from '@playwright/test';
import type { DevSite } from './devsite';
import { choose, FILE, pagePoint, pumpStation, record, settled, showTags, undoAll } from './editor';
import { instantiate } from '../src/lib/symbols/instantiate';
import { symbolById } from '../src/lib/symbols/manifest';
import { findSymbols } from '../src/lib/symbols/search';
import { freeInstanceId } from '../src/lib/editor/instances';
import { recognise } from './recognised';
import { sourceOf } from './symbols';

const EMPTY = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 320" font-family="sans-serif" font-size="14">\n  <title>Pump station</title>\n</svg>\n';

let site: DevSite;

test.beforeEach(async () => {
  site = await pumpStation();
  site.write(FILE, EMPTY);
});

test.afterEach(async () => {
  await site.stop();
});

async function openEmpty(page: Page): Promise<void> {
  await page.goto(`${site.base}/#/edit/pump_station`);
  await expect(page.getByTestId('editor')).toHaveAttribute('data-phase', 'ready', { timeout: 20_000 });
  await expect(page.getByTestId('write-status')).toHaveText('All changes written');
  await page.getByRole('tab', { name: 'Objects' }).click();
  await expect(page.getByTestId('objects')).toBeVisible();
}

function writes(traffic: ReturnType<typeof record>) {
  return traffic.writes();
}

function expectedFragment(id: string, symbol: string, x: number, y: number): string {
  const spec = symbolById(symbol);
  if (!spec) throw new Error(symbol);
  return instantiate(spec, sourceOf(spec), { id, x, y }, new Set()).fragment.replace(/\n/g, '\n  ');
}

test('REQ-VIS-026: search finds symbols by name and keyword', () => {
  const names = (query: string) => findSymbols(query).map((s) => s.id);
  expect(names('pump')).toEqual(expect.arrayContaining(['pump-centrifugal', 'pump-positive-displacement']));
  expect(names('MOV')).toEqual(['valve-motorized']);
  expect(names('VFD')).toContain('vfd');
  expect(names('valve').every((id) => id.startsWith('valve') || id.includes('valve'))).toBe(true);
  expect(names('zzzz')).toEqual([]);
});

test('REQ-VIS-026: instance ids are distinct and recognised from the file alone', () => {
  const spec = symbolById('pump-centrifugal');
  if (!spec) throw new Error('no pump');
  const source = sourceOf(spec);
  const first = freeInstanceId(spec, source, new Set());
  const second = freeInstanceId(spec, source, new Set(instantiate(spec, source, { id: first, x: 0, y: 0 }, new Set()).ids));
  expect(first).toBe('pump_centrifugal_1');
  expect(second).toBe('pump_centrifugal_2');
  expect(recognise({ name: 'g', attributes: { id: 'pump_1' }, children: [], path: [0], text: '' })).toBeNull();
});

test('REQ-VIS-026: Enter places one symbol with one writing request, the file gains the predicted fragment, undo restores the bytes', async ({ page }) => {
  const traffic = record(page);
  await openEmpty(page);
  await page.getByTestId('symbol-pump-centrifugal').focus();
  await page.keyboard.press('Enter');
  await settled(page);
  expect(writes(traffic)).toHaveLength(1);
  const after = site.read(FILE);
  const id = 'pump_centrifugal_1';
  const placed = after.slice(after.indexOf('<g id="pump_centrifugal_1"'), after.indexOf('</g>', after.indexOf('<g id="pump_centrifugal_1"')) + 4);
  const [, x, y] = /translate\((\d+) (\d+)\)/.exec(placed) ?? [];
  const wanted = expectedFragment(id, 'pump-centrifugal', Number(x), Number(y));
  expect(placed.replace(/\s+/g, ' ')).toBe(wanted.replace(/\s+/g, ' '));
  await expect(page.getByTestId('inspector-title')).toHaveText(`Centrifugal pump · ${id}`);
  await undoAll(page, site, EMPTY);
});

test('REQ-VIS-026: dragging a tile shows the footprint and drops one symbol; a second placement gets a new id', async ({ page }) => {
  const traffic = record(page);
  await openEmpty(page);
  const stage = await page.getByTestId('editor-page').boundingBox();
  const at = await pagePoint(page, 100, 100);
  if (!stage) throw new Error('no page');
  const tile = page.getByTestId('symbol-valve-gate');
  await tile.dragTo(page.getByTestId('editor-page'), { targetPosition: { x: at.x - stage.x, y: at.y - stage.y } });
  await settled(page);
  await page.getByTestId('symbol-valve-gate').dblclick();
  await settled(page);
  expect(writes(traffic)).toHaveLength(2);
  const text = site.read(FILE);
  expect(text).toContain('<g id="valve_gate_1"');
  expect(text).toContain('<g id="valve_gate_2"');
  expect(text).toContain('id="valve_gate_1-body"');
  expect(text).toContain('id="valve_gate_2-body"');
  await undoAll(page, site, EMPTY);
});

test('REQ-VIS-026: an instance has no Style group, keeps Address and Kind under a collapsed Advanced, shows its slot neutrally, and counts as one object', async ({ page }) => {
  await openEmpty(page);
  await page.getByTestId('symbol-pump-centrifugal').dblclick();
  await settled(page);
  const inspector = page.getByTestId('inspector');
  await expect(inspector.getByRole('button', { name: 'Style' })).toHaveCount(0);
  await expect(inspector.getByRole('button', { name: 'Advanced' })).toHaveAttribute('aria-expanded', 'false');
  await expect(page.getByTestId('inspector-address')).toHaveCount(0);
  const neutral = async () => {
    await page.mouse.move(0, 0);
    await page.getByTestId('slot-state').evaluate((slot) => (slot as HTMLElement).blur());
    return page.getByTestId('slot-state').evaluate((slot) => {
      const probe = document.createElement('i');
      slot.append(probe);
      probe.style.color = 'var(--accent)';
      const accent = getComputedStyle(probe).color;
      probe.remove();
      const style = getComputedStyle(slot);
      return [style.color, style.borderTopColor, style.backgroundColor].includes(accent);
    });
  };
  expect(await neutral()).toBe(false);
  await page.getByTestId('slot-state').click();
  await page.getByTestId('picker-search').fill('running');
  await page.keyboard.press('Enter');
  await settled(page);
  expect(await neutral()).toBe(false);
  await page.keyboard.press('Escape');
  await expect(page.getByTestId('page-count-objects')).toHaveText('1');
  await expect(page.getByTestId('page-count-bound')).toHaveText('1');
  await expect(page.getByTestId('page-count-unbound')).toHaveText('0');
});

test('REQ-VIS-026: binding a state slot, a level slot and a command slot writes the manifest attributes and validates on the server', async ({ page }) => {
  const traffic = record(page);
  await openEmpty(page);
  await page.getByTestId('symbol-pump-centrifugal').dblclick();
  await settled(page);
  await expect(page.getByTestId('slot-state-value')).toHaveText('Not bound');
  await page.getByTestId('slot-state').click();
  await page.getByTestId('picker-search').fill('running');
  await page.keyboard.press('Enter');
  await settled(page);
  const after = site.read(FILE);
  expect(after).toContain('id="pump_centrifugal_1-body"');
  expect(after).toMatch(/<circle[^>]*data-iron-tag="pump_1.running"[^>]*data-iron-class-true="state-on"[^>]*data-iron-class-false="state-off"/);
  await expect(page.getByTestId('slot-state-value')).toHaveText('pump_1.running');
  expect(writes(traffic)).toHaveLength(2);
  await page.getByTestId('slot-fault').click();
  await page.getByTestId('picker-search').fill('fault');
  await page.keyboard.press('Enter');
  await settled(page);
  expect(site.read(FILE)).toMatch(/id="pump_centrifugal_1-fault"[^>]*data-iron-tag="pump_1.fault"|data-iron-tag="pump_1.fault"[^>]*id="pump_centrifugal_1-fault"/);
  await page.getByTestId('symbol-tank-vertical').dblclick();
  await settled(page);
  await page.getByTestId('slot-level').click();
  await page.getByTestId('picker-search').fill('tank_level');
  await page.keyboard.press('Enter');
  await settled(page);
  expect(site.read(FILE)).toContain('data-iron-fill="vertical"');
  expect(site.read(FILE)).toContain('data-iron-tag="station.tank_level"');
  await page.getByTestId('symbol-command-button').dblclick();
  await settled(page);
  await page.getByTestId('slot-command').click();
  await page.keyboard.type('pump_1.run');
  await page.keyboard.press('Enter');
  await settled(page);
  expect(site.read(FILE)).toMatch(/data-iron-command="pump_1.run"[^>]*data-iron-command-value="true"|data-iron-command-value="true"[^>]*data-iron-command="pump_1.run"/);
  await undoAll(page, site, EMPTY);
});

test('REQ-VIS-026: a numeric tag on a state slot is refused by the server, writes nothing and shows the diagnostic on the row', async ({ page }) => {
  const traffic = record(page);
  await openEmpty(page);
  await page.getByTestId('symbol-pump-centrifugal').dblclick();
  await settled(page);
  const before = site.read(FILE);
  await page.getByTestId('slot-state').click();
  await page.getByText('Show tags of every type').click();
  await page.getByTestId('picker-search').fill('station.flow');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('inspector-refusal').first()).toBeVisible();
  await expect(page.getByTestId('inspector-refusal').first()).toHaveAttribute('data-field', 'slot:state');
  expect(site.read(FILE)).toBe(before);
  expect(writes(traffic)).toHaveLength(1);
});

test('REQ-VIS-026: from an empty mimic to a placed and bound pump with the keyboard only', async ({ page }) => {
  await openEmpty(page);
  await page.getByTestId('objects-search').focus();
  await page.keyboard.type('centrifugal');
  await page.keyboard.press('Enter');
  await settled(page);
  expect(site.read(FILE)).toContain('<g id="pump_centrifugal_1"');
  await page.getByTestId('slot-state').focus();
  await page.keyboard.press('Enter');
  await page.keyboard.type('running');
  await page.keyboard.press('Enter');
  await settled(page);
  expect(site.read(FILE)).toContain('data-iron-tag="pump_1.running"');
});

test('REQ-VIS-026: a tag dropped on an instance binds the one compatible slot', async ({ page }) => {
  await openEmpty(page);
  await page.getByTestId('symbol-tank-vertical').dblclick();
  await settled(page);
  const [, x, y] = /translate\((\d+) (\d+)\)/.exec(site.read(FILE)) ?? [];
  await showTags(page);
  const stage = await page.getByTestId('editor-page').boundingBox();
  const at = await pagePoint(page, Number(x) + 10, Number(y) + 60);
  if (!stage) throw new Error('no page');
  await page.getByTestId('tags-list').locator('[data-tag="station.tank_level"]').dragTo(page.getByTestId('editor-page'), { targetPosition: { x: at.x - stage.x, y: at.y - stage.y } });
  await settled(page);
  expect(site.read(FILE)).toContain('data-iron-tag="station.tank_level"');
  expect(site.read(FILE)).toContain('data-iron-fill="vertical"');
});

test('REQ-VIS-026: the size presets re-create the instance scale in one request and undo restores the bytes', async ({ page }) => {
  const traffic = record(page);
  await openEmpty(page);
  await page.getByTestId('symbol-pump-centrifugal').dblclick();
  await settled(page);
  const placed = site.read(FILE);
  await page.getByTestId('instance-size').selectOption('200');
  await settled(page);
  expect(writes(traffic)).toHaveLength(2);
  expect(site.read(FILE)).toMatch(/transform="translate\(\d+ \d+\) scale\(2\)"/);
  await page.getByTestId('instance-size').selectOption('100');
  await settled(page);
  expect(site.read(FILE)).toBe(placed);
  await undoAll(page, site, EMPTY);
});

test('REQ-VIS-026: renaming an instance to P101 renames its parts in one request, keeps its slots, a bound slot still writes, and two undos restore the bytes', async ({ page }) => {
  const traffic = record(page);
  await openEmpty(page);
  await page.getByTestId('symbol-pump-centrifugal').dblclick();
  await settled(page);
  const before = traffic.writes().length;
  await page.getByTestId('inspector-name').fill('P101');
  await page.keyboard.press('Enter');
  await settled(page);
  expect(traffic.writes().length - before).toBe(1);
  const renamed = site.read(FILE);
  expect(renamed).toContain('<g id="P101"');
  expect(renamed).toContain('id="P101-body"');
  expect(renamed).not.toContain('pump_centrifugal_1');
  await expect(page.getByTestId('slot-fault')).toBeVisible();
  await page.getByTestId('slot-fault').click();
  await page.getByTestId('picker-search').fill('fault');
  await page.keyboard.press('Enter');
  await settled(page);
  expect(site.read(FILE)).toMatch(/id="P101-fault"[^>]*data-iron-tag="pump_1.fault"|data-iron-tag="pump_1.fault"[^>]*id="P101-fault"/);
  expect(site.read(FILE)).not.toContain('pump_centrifugal_1');
  await undoAll(page, site, EMPTY);
});

test('REQ-VIS-026: a size change on an instance whose transform is not in the written form is refused with the reason', async ({ page }) => {
  const fragment = expectedFragment('pump_centrifugal_1', 'pump-centrifugal', 40, 40).replace(/transform="[^"]*"/, 'transform="matrix(1 0 0 1 40 40)"');
  const odd = EMPTY.replace('</svg>', `  ${fragment}\n</svg>`);
  site.write(FILE, odd);
  await openEmpty(page);
  await choose(page, [1]);
  await page.getByTestId('instance-size').selectOption('200');
  await expect(page.getByTestId('editor-notice')).toContainText('transform is not in the form the editor writes');
  expect(site.read(FILE)).toBe(odd);
});

test('REQ-VIS-026: the on-canvas readout and the inspector show the same left and top for an instance', async ({ page }) => {
  await openEmpty(page);
  await page.getByTestId('symbol-pump-centrifugal').dblclick();
  await settled(page);
  const left = await page.getByTestId('field-left').inputValue();
  const top = await page.getByTestId('field-top').inputValue();
  await expect(page.getByTestId('readout')).toHaveText(`left ${left}  top ${top}`);
});

test('REQ-VIS-026: every palette label fits its two lines, the last row is reachable above the hint, and a symbol without slots says so', async ({ page }) => {
  await openEmpty(page);
  const clipped = await page.locator('[data-symbol] .name').evaluateAll((names) => names.filter((n) => n.scrollHeight > n.clientHeight + 1 || n.scrollWidth > n.clientWidth + 1).map((n) => n.textContent));
  expect(clipped).toEqual([]);
  const scroll = page.locator('[data-testid="objects"] .scroll');
  await scroll.evaluate((element) => element.scrollTo(0, element.scrollHeight));
  const geometry = await page.evaluate(() => {
    const area = (document.querySelector('[data-testid="objects"] .scroll') as HTMLElement).getBoundingClientRect();
    const hint = (document.querySelector('[data-testid="objects"] .hint') as HTMLElement).getBoundingClientRect();
    const tiles = [...document.querySelectorAll('[data-symbol]')];
    const last = tiles[tiles.length - 1].getBoundingClientRect();
    return { areaAboveHint: area.bottom <= hint.top + 0.5, lastInsideArea: last.bottom <= area.bottom + 0.5 };
  });
  expect(geometry).toEqual({ areaAboveHint: true, lastInsideArea: true });
  await expect(page.getByTestId('symbol-valve-check')).toHaveAttribute('title', /No bindable parts/);
  await expect(page.getByTestId('symbol-pipe-elbow')).toHaveAttribute('title', /No bindable parts/);
  await page.getByTestId('symbol-instrument-field').dblclick();
  await settled(page);
  await expect(page.getByTestId('instance-no-slots')).toHaveText('No bindable parts.');
});
