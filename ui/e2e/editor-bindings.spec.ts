import { expect, type Page, test } from '@playwright/test';
import type { DevSite } from './devsite';
import { changedLines, choose, drawn, FILE, openEditor, pagePoint, PUMP, pumpStation, record, row, RUN_BUTTON, settled, showTags, undoAll, type Traffic } from './editor';

let site: DevSite;
let original: string;

test.beforeEach(async () => {
  site = await pumpStation();
  original = site.read(FILE);
});

test.afterEach(async () => {
  await site.stop();
});

const PRESSURE = [11];
const FLOW = [12];
const TANK_FILL = [2];

function checkedThenWritten(traffic: Traffic, from: number): void {
  const sent = traffic.edits.slice(from);
  const writes = sent.filter((e) => e.dry_run !== true);
  expect(writes, 'one gesture, one writing request').toHaveLength(1);
  const at = sent.indexOf(writes[0]);
  expect(sent.slice(0, at).some((e) => e.dry_run === true && JSON.stringify(e.edits) === JSON.stringify(writes[0].edits)), 'the same edits were dry-run first').toBe(true);
}

async function dropTag(page: Page, tag: string, x: number, y: number): Promise<void> {
  await showTags(page);
  const stage = await page.getByTestId('editor-page').boundingBox();
  const at = await pagePoint(page, x, y);
  if (!stage) throw new Error('the page is not drawn');
  await page.getByTestId('tags-list').locator(`[data-tag="${tag}"]`).dragTo(page.getByTestId('editor-page'), { targetPosition: { x: at.x - stage.x, y: at.y - stage.y } });
}

test('REQ-VIS-023, REQ-VIS-011: a state row is dry-run, then written in one request touching only the element’s opening tag; the live value marks its row NOW in text', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, PUMP);
  await expect(page.getByTestId('row-class-false')).toHaveAttribute('data-now', 'true');
  await expect(page.getByTestId('row-class-false').getByTestId('now-mark')).toHaveText(/now/);
  await expect(page.getByTestId('row-class-true').getByTestId('now-mark')).toHaveCount(0);
  await page.getByTestId('select-class-true').selectOption('fill-green-500');
  await settled(page);
  checkedThenWritten(traffic, 0);
  const after = site.read(FILE);
  expect(changedLines(original, after).map((c) => c.line)).toEqual([13]);
  expect(changedLines(original, after)[0].after).toContain('data-iron-class-true="fill-green-500"');
  await expect(page.getByTestId('changes-steps-count')).toHaveText('1');
  await page.getByTestId('select-class-false').selectOption('');
  await settled(page);
  expect(site.read(FILE)).not.toContain('data-iron-class-false');
  await undoAll(page, site, original);
});

test('REQ-VIS-024: a value the server refuses is shown on its row, at the element, and in the strip; nothing is written', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, [1]);
  await page.getByTestId('style-fill').fill('url(http://example.com/x)');
  await page.getByTestId('style-fill').press('Enter');
  await expect(page.getByTestId('inspector-refusal')).toHaveAttribute('data-field', 'style');
  await expect(page.getByTestId('refused-mark')).toHaveAttribute('data-path', '1');
  await expect(page.locator('[data-testid^="strip-IRON-"]').first()).toContainText(`${FILE}:4:3`);
  expect(traffic.writes()).toEqual([]);
  expect(site.read(FILE)).toBe(original);
  await page.getByTestId('swatch-fill-currentColor').click();
  await settled(page);
  expect(changedLines(original, site.read(FILE))[0].after).toContain('fill="currentColor"');
  await expect(page.getByTestId('inspector-refusal')).toHaveCount(0);
  await undoAll(page, site, original);
});

test('REQ-VIS-010: the format builder writes the printf text it shows, the preview follows the live value, and a text the validator would refuse is stopped before anything is sent', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, PRESSURE);
  await expect(page.getByTestId('format-text')).toHaveValue('%.1f bar');
  await expect(page.getByTestId('format-preview')).toHaveText(/^now \d+\.\d bar$/);
  await page.getByTestId('format-decimals').selectOption('2');
  await settled(page);
  expect(site.read(FILE)).toContain('data-iron-format="%.2f bar"');
  await expect(page.getByTestId('format-preview')).toHaveText(/^now \d+\.\d{2} bar$/);
  await page.getByTestId('format-unit').uncheck();
  await settled(page);
  expect(site.read(FILE)).toContain('data-iron-format="%.2f"');
  const sent = traffic.writes().length;
  await page.getByTestId('format-text').fill('%d and %d');
  await page.getByTestId('format-text').press('Enter');
  await expect(page.getByTestId('format-problem')).toContainText('more than one conversion');
  expect(traffic.writes()).toHaveLength(sent);
  await page.getByTestId('format-text').fill('P %.1f bar');
  await page.getByTestId('format-text').press('Enter');
  await settled(page);
  expect(site.read(FILE)).toContain('data-iron-format="P %.1f bar"');
  expect(changedLines(original, site.read(FILE)).map((c) => c.line)).toEqual([22]);
  await undoAll(page, site, original);
});

test('REQ-VIS-010: a fill keeps its range: the range is edited in place, and removing the fill removes both attributes in one request; undo gives back every byte', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, TANK_FILL);
  await expect(page.getByTestId('fill-preview')).toHaveText(/^now \d+ % full$/);
  await page.getByTestId('range-max').fill('120');
  await page.getByTestId('range-max').press('Enter');
  await settled(page);
  expect(site.read(FILE)).toContain('data-iron-range="[0, 120]"');
  await page.getByTestId('range-min').fill('130');
  await page.getByTestId('range-min').press('Enter');
  await expect(page.getByTestId('row-fill').locator('xpath=following-sibling::tr[1]')).toContainText('below its maximum');
  const sent = traffic.writes().length;
  await page.getByTestId('row-fill').getByTestId('remove-effect').click();
  await settled(page);
  expect(traffic.writes()).toHaveLength(sent + 1);
  expect(traffic.writes().at(-1)?.edits.map((e) => e.attribute)).toEqual(['data-iron-fill', 'data-iron-range']);
  expect(site.read(FILE)).not.toContain('data-iron-fill');
  await undoAll(page, site, original);
});

test('REQ-VIS-010: a colour map is a table of ascending stops that blend; an out-of-order stop is refused in place, and added stops are written in one request each', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, PRESSURE);
  await page.getByTestId('add-color-map').click();
  await settled(page);
  expect(site.read(FILE)).toContain('data-iron-color-map="0:#6b7280 10:#dc2626"');
  await expect(page.getByTestId('color-strip')).toBeVisible();
  await expect(page.getByTestId('color-now')).toBeVisible();
  await expect(page.getByTestId('binding-table')).toContainText('Colours blend between stops');
  const sent = traffic.writes().length;
  await page.getByTestId('stop-value-1').fill('-1');
  await page.getByTestId('stop-value-1').press('Tab');
  await expect(page.getByTestId('stop-problem')).toContainText('values ascend');
  expect(traffic.writes()).toHaveLength(sent);
  await page.getByTestId('stop-value-1').fill('10');
  await page.getByTestId('stop-value-1').press('Tab');
  await page.getByTestId('stop-add').click();
  await settled(page);
  expect(site.read(FILE)).toContain('data-iron-color-map="0:#6b7280 5:#dc2626 10:#dc2626"');
  expect(traffic.writes()).toHaveLength(sent + 1);
  await undoAll(page, site, original);
});

test('REQ-VIS-012, REQ-VIS-025: a command is bound from a searchable list showing its type and what it needs; the value is typed by the command; Edit mode never sends it', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, RUN_BUTTON);
  await expect(page.getByTestId('command-summary')).toContainText('bool · needs operator · asks to confirm');
  await expect(page.getByTestId('command-summary')).toContainText('Edit mode never sends it');
  await page.getByTestId('command-value').selectOption('false');
  await settled(page);
  expect(changedLines(original, site.read(FILE))).toEqual([{ line: 25, before: expect.any(String), after: '  <g data-iron-command="pump_1.run" data-iron-command-value="false">' }]);
  await page.getByTestId('command-control').click();
  await expect(page.getByTestId('command-pick-list').locator('[data-command="pump_1.run"]')).toContainText('bool · needs operator · asks to confirm');
  await page.keyboard.press('Escape');
  await page.getByTestId('row-command').getByTestId('remove-effect').click();
  await settled(page);
  expect(traffic.writes().at(-1)?.edits.map((e) => e.attribute)).toEqual(['data-iron-command', 'data-iron-command-value']);
  await drawn(page, RUN_BUTTON).locator('text').click();
  await page.waitForTimeout(300);
  expect(traffic.commands).toEqual([]);
  await undoAll(page, site, original);
});

test('REQ-VIS-023: a change to a multi-selection shows what they share and “mixed” where they differ, and applies to all in one request', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, PRESSURE, FLOW);
  await expect(page.getByTestId('bound-tag')).toHaveText('mixed');
  await expect(page.getByTestId('format-text')).toHaveAttribute('placeholder', 'mixed');
  await page.getByTestId('format-text').fill('%.2f');
  await page.getByTestId('format-text').press('Enter');
  await settled(page);
  expect(traffic.writes()).toHaveLength(1);
  expect(traffic.writes()[0].edits.map((e) => String(e.element))).toEqual(['11', '12']);
  expect(changedLines(original, site.read(FILE)).map((c) => c.line)).toEqual([22, 23]);
  await undoAll(page, site, original);
});

test('a tag dropped on the tag row of the table binds it there, checked first, in one request', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await choose(page, [3]);
  await showTags(page);
  await page.getByTestId('tags-list').locator('[data-tag="station.flow"]').dragTo(page.getByTestId('binding-row'));
  await settled(page);
  checkedThenWritten(traffic, 0);
  expect(changedLines(original, site.read(FILE))[0].after).toContain('>Tank</text>'.replace('>', ' data-iron-tag="station.flow">'));
  await undoAll(page, site, original);
});

test('REQ-VIS-023, REQ-VIS-028: a tag dropped on empty page is a finished element on the grid, one group with an id, in one request; undo removes it byte for byte', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await dropTag(page, 'station.flow', 43, 288);
  await settled(page);
  checkedThenWritten(traffic, 0);
  const add = traffic.writes()[0].edits[0] as { op: string; fragment?: string; parent?: number[] };
  expect(add.op).toBe('add');
  expect(add.fragment).toContain('<g id="station_flow">');
  expect(add.fragment).toContain('<text x="40" y="305">Flow</text>');
  expect(add.fragment).toContain('data-iron-format="%.1f m³/h"');
  await expect(page.getByTestId('inspector-address')).toHaveText('#station_flow');
  await expect(page.getByTestId('binding-table')).toBeVisible();
  await expect(drawn(page, [15, 1])).toHaveText(/^\d+\.\d m³\/h$/, { timeout: 15_000 });
  await page.getByTestId('editor-page').focus();
  await page.keyboard.press('Escape');
  await showTags(page);
  await page.getByTestId('tags-search').fill('pump_1.fault');
  await page.getByTestId('tags-search').press('Enter');
  await settled(page);
  expect(site.read(FILE)).toContain('<g id="pump_1_fault">');
  expect(site.read(FILE)).toContain('data-iron-quality="pump_1.fault"');
  await expect(page.getByTestId('changes-steps-count')).toHaveText('2');
  await undoAll(page, site, original);
});

test('a command dropped on the page becomes its button; the insert tools draw a rectangle by drag and a text by key, and a double-click edits the text in place', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await showTags(page);
  await page.getByTestId('browse-commands').click();
  const stage = await page.getByTestId('editor-page').boundingBox();
  const at = await pagePoint(page, 580, 250);
  if (!stage) throw new Error('the page is not drawn');
  await page.getByTestId('commands-list').locator('[data-command="pump_1.run"]').dragTo(page.getByTestId('editor-page'), { targetPosition: { x: at.x - stage.x, y: at.y - stage.y } });
  await settled(page);
  expect(site.read(FILE)).toContain('<g id="pump_1_run" data-iron-command="pump_1.run" data-iron-command-value="true">');
  await page.getByTestId('insert-rect').click();
  await expect(page.getByTestId('insert-armed')).toBeVisible();
  const from = await pagePoint(page, 20, 20);
  const to = await pagePoint(page, 81, 49);
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(to.x, to.y, { steps: 6 });
  await expect(page.getByTestId('draft')).toBeVisible();
  await page.mouse.up();
  await settled(page);
  expect(site.read(FILE)).toContain('<rect x="20" y="20" width="60" height="30" fill="none" stroke="currentColor" stroke-width="2"/>');
  await page.getByTestId('insert-text').focus();
  await page.keyboard.press('Enter');
  await settled(page);
  expect(site.read(FILE)).toMatch(/<text x="\d+" y="\d+">Text<\/text>/);
  const text = await drawn(page, [17]).boundingBox();
  await page.mouse.dblclick((text?.x ?? 0) + 4, (text?.y ?? 0) + 4);
  await page.getByTestId('inplace-text').fill('Station');
  await page.getByTestId('inplace-text').press('Enter');
  await settled(page);
  expect(site.read(FILE)).toMatch(/<text x="\d+" y="\d+">Station<\/text>/);
  expect(traffic.writes()).toHaveLength(4);
  expect(traffic.commands).toEqual([]);
  await undoAll(page, site, original);
});

test('the changes view names each step in words and shows the file now against the file as the session opened it', async ({ page }) => {
  await openEditor(page, site);
  await choose(page, PUMP);
  await page.getByTestId('select-class-true').selectOption('fill-green-500');
  await settled(page);
  await choose(page, PRESSURE);
  await page.getByTestId('format-decimals').selectOption('0');
  await settled(page);
  await expect(page.getByTestId('changes-steps-count')).toHaveText('2');
  await page.getByTestId('changes-toggle').click();
  const steps = page.getByTestId('changes-steps');
  await expect(steps.locator('li').first()).toHaveText(/^set the format of text \/11 to "%\.0f bar"/);
  await expect(steps.locator('li').nth(1)).toHaveText('set the class while true of circle /7/0 to "fill-green-500"');
  await expect(page.getByTestId('changes-count')).toHaveText('2 lines added, 2 removed');
  await expect(page.getByTestId('changes-diff').locator('[data-kind="added"]')).toHaveCount(2);
  await expect(page.getByTestId('changes-panel')).toContainText('git diff');
  await page.getByTestId('undo').click();
  await settled(page);
  await expect(page.getByTestId('changes-steps-count')).toHaveText('1');
  await expect(page.getByTestId('changes-count')).toHaveText('1 line added, 1 removed');
  await undoAll(page, site, original);
  await expect(page.getByTestId('changes-diff')).toContainText('as it was when the session opened it');
});

test('REQ-VIS-010: unbinding takes the tag and every effect that reads it and nothing else, shown by the whole file text, for a state element, a filled rect, and a coloured text', async ({ page }) => {
  const circle = `<circle data-iron-tag="pump_1.fault" data-iron-visible-true="" data-iron-class-true="fill-red-500" data-iron-class-false="state-off" data-iron-animate-true="pulse"`;
  const withEffects = original
    .replace('<circle data-iron-tag="pump_1.fault" data-iron-visible-true="" data-iron-class-true="fill-red-500"', circle)
    .replace('data-iron-format="%.1f bar"', 'data-iron-format="%.1f bar" data-iron-color-map="0:#6b7280 80:#dc2626"');
  expect(withEffects).not.toBe(original);
  site.write(FILE, withEffects);
  const traffic = record(page);
  await openEditor(page, site);

  await choose(page, [9]);
  await page.getByTestId('unbind').click();
  await settled(page);
  const circleOff = withEffects.replace(circle, '<circle');
  expect(site.read(FILE)).toBe(circleOff);

  await choose(page, TANK_FILL);
  await page.getByTestId('unbind').click();
  await settled(page);
  const tankOff = circleOff.replace('<rect data-iron-tag="station.tank_level" data-iron-fill="vertical" data-iron-range="[0, 100]"\n        x="43"', '<rect\n        x="43"');
  expect(tankOff).not.toBe(circleOff);
  expect(site.read(FILE)).toBe(tankOff);

  await choose(page, PRESSURE);
  await page.getByTestId('unbind').click();
  await settled(page);
  const pressureOff = tankOff.replace('<text data-iron-tag="station.discharge_pressure" data-iron-format="%.1f bar" data-iron-color-map="0:#6b7280 80:#dc2626" x="420"', '<text x="420"');
  expect(pressureOff).not.toBe(tankOff);
  expect(site.read(FILE)).toBe(pressureOff);
  expect(traffic.writes()).toHaveLength(3);

  for (const expected of [tankOff, circleOff, withEffects]) {
    await page.getByTestId('undo').click();
    await settled(page);
    expect(site.read(FILE)).toBe(expected);
  }
});

test('a line whose snapped ends coincide is refused like a zero-size rectangle, with the reason, and writes nothing', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  await page.getByTestId('insert-line').click();
  const from = await pagePoint(page, 20, 20);
  const near = await pagePoint(page, 24, 23);
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(near.x, near.y, { steps: 4 });
  await page.mouse.up();
  await expect(page.getByTestId('editor-notice')).toContainText('A line needs two different ends');
  expect(traffic.writes()).toEqual([]);
  expect(site.read(FILE)).toBe(original);
});
