import { expect, type Page, test } from '@playwright/test';
import { newProject, runDev, type DevSite } from './devsite';
import { arrange, choose, FILE, openEditor, pumpStation, record, settled, undoAll } from './editor';

async function press(page: Page, testId: string, key = 'Enter'): Promise<void> {
  await page.getByTestId(testId).focus();
  await page.keyboard.press(key);
}

test('REQ-VIS-026: from an empty project to a bound, live screen by keyboard alone: a new mimic, a tag placed, its format, a command button, a shape, the changes view, undo', async ({ page }) => {
  const site: DevSite = await runDev(newProject('greenhouse'));
  try {
    const file = 'config/mimics/site.svg';
    const traffic = record(page);
    await page.goto(`${site.base}/#/mimics`);
    await press(page, 'mimic-new');
    await expect(page.getByTestId('new-mimic-name')).toHaveValue('site');
    await page.getByTestId('new-mimic-name').focus();
    await page.keyboard.press('End');
    await page.keyboard.type('!');
    await expect(page.getByTestId('new-mimic-name-note')).toContainText('lowercase');
    await page.keyboard.press('Backspace');
    await expect(page.getByTestId('new-mimic-name-note')).toContainText('config/mimics/site.svg');
    await press(page, 'new-mimic-create');
    await expect(page.getByTestId('editor')).toHaveAttribute('data-phase', 'ready', { timeout: 20_000 });
    await expect(page.getByTestId('page-hint')).toBeVisible();
    expect(traffic.writes()).toHaveLength(1);
    expect(site.read(file)).toBe('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1280 720">\n  <title>site</title>\n</svg>\n');

    await press(page, 'left-tab-tags');
    await page.getByTestId('tags-search').focus();
    await page.keyboard.type('zone_1.air_temperature');
    await page.keyboard.press('Enter');
    await settled(page);
    expect(site.read(file)).toContain('<g id="zone_1_air_temperature" font-family="sans-serif" font-size="14">');
    await expect(page.getByTestId('inspector-address')).toHaveText('#zone_1_air_temperature');
    await expect(page.locator('[data-testid="editor-page"] .mimic text[data-iron-tag]')).toHaveText(/^-?\d+\.\d °C$/, { timeout: 15_000 });
    await page.getByTestId('editor-page').focus();
    await page.keyboard.press('Escape');
    await page.getByTestId('tags-search').fill('zone_1.humidity');
    await page.keyboard.press('Enter');
    await settled(page);
    const first = /<text x="(\d+)" y="(\d+)">Air temperature/.exec(site.read(file));
    const second = /<text x="(\d+)" y="(\d+)">Humidity/.exec(site.read(file));
    expect(second?.[1], 'the next one by key goes under the last').toBe(first?.[1]);
    expect(Number(second?.[2])).toBe(Number(first?.[2]) + 20);
    await choose(page, [1]);

    await page.getByTestId('format-decimals').focus();
    await page.keyboard.press('ArrowDown');
    await settled(page);
    expect(site.read(file)).toContain('data-iron-format="%.2f °C"');

    await page.getByTestId('editor-page').focus();
    await page.keyboard.press('Escape');
    await press(page, 'left-tab-tags');
    await press(page, 'browse-commands', ' ');
    await page.getByTestId('commands-search').focus();
    await page.keyboard.type('grow_lights');
    await page.keyboard.press('Enter');
    await settled(page);
    expect(site.read(file)).toContain('data-iron-command="site.grow_lights" data-iron-command-value="true"');

    await page.getByTestId('editor-page').focus();
    await page.keyboard.press('Escape');
    await press(page, 'insert-ellipse');
    await settled(page);
    expect(site.read(file)).toContain('<ellipse');

    await press(page, 'changes-toggle');
    await expect(page.getByTestId('changes-steps').locator('li')).toHaveCount(5);
    await expect(page.getByTestId('changes-steps').locator('li').last()).toContainText('created value text #zone_1_air_temperature');
    expect(traffic.writes()).toHaveLength(6);
    expect(traffic.commands).toEqual([]);

    await page.getByTestId('editor-page').focus();
    for (let i = 0; i < 5; i++) {
      await page.keyboard.press('ControlOrMeta+z');
      await settled(page);
    }
    expect(site.read(file)).toBe('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1280 720">\n  <title>site</title>\n</svg>\n');
  } finally {
    await site.stop();
  }
});

test('REQ-VIS-026: every row of the binding table is operated by keyboard: state classes, animate and visible, a fill and its range, a colour map, quality, a command value, a text, a style, unbinding, and align', async ({ page }) => {
  const site = await pumpStation();
  try {
    const original = site.read(FILE);
    await openEditor(page, site);
    await choose(page, [7, 0]);
    await page.getByTestId('select-class-true').focus();
    await page.keyboard.press('ArrowDown');
    await settled(page);
    expect(site.read(FILE)).not.toContain('data-iron-class-true="state-on" data-iron-class-false');
    await press(page, 'add-animate');
    await settled(page);
    expect(site.read(FILE)).toContain('data-iron-animate-true="spin"');
    await page.getByTestId('select-animate-true').focus();
    await page.keyboard.press('ArrowDown');
    await settled(page);
    expect(site.read(FILE)).toContain('data-iron-animate-true="flow"');
    await choose(page, [3]);
    await page.getByTestId('text-content').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('Break tank');
    await page.keyboard.press('Enter');
    await settled(page);
    expect(site.read(FILE)).toContain('>Break tank</text>');
    await press(page, 'swatch-fill-#6b7280');
    await settled(page);
    expect(site.read(FILE)).toContain('font-weight="bold" fill="#6b7280">Break tank');
    await choose(page, [12]);
    await press(page, 'unbind');
    await settled(page);
    expect(site.read(FILE)).not.toContain('data-iron-format="%.0f m³/h"');

    await choose(page, [2]);
    await page.getByTestId('range-max').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('90');
    await page.keyboard.press('Enter');
    await settled(page);
    expect(site.read(FILE)).toContain('data-iron-range="[0, 90]"');
    await page.getByTestId('fill-direction').focus();
    await page.keyboard.press('ArrowDown');
    await settled(page);
    expect(site.read(FILE)).toContain('data-iron-fill="horizontal"');
    await press(page, 'add-color-map');
    await settled(page);
    await page.getByTestId('stop-value-1').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('80');
    await page.keyboard.press('Tab');
    await settled(page);
    expect(site.read(FILE)).toContain('data-iron-color-map="0:#6b7280 80:#dc2626"');
    await page.getByTestId('row-color-map').getByTestId('remove-effect').focus();
    await page.keyboard.press('Enter');
    await settled(page);
    expect(site.read(FILE)).not.toContain('data-iron-color-map');

    await choose(page, [9]);
    await page.getByTestId('select-visible-false').focus();
    await page.keyboard.press('ArrowUp');
    await settled(page);
    expect(site.read(FILE)).toContain('data-iron-tag="pump_1.fault" data-iron-class-true="fill-red-500"');
    expect(site.read(FILE)).not.toContain('data-iron-visible-true=""');

    await choose(page, [5]);
    await page.getByTestId('row-quality').getByTestId('remove-effect').focus();
    await page.keyboard.press('Enter');
    await settled(page);
    expect(site.read(FILE)).not.toContain('data-iron-quality="station.tank_level"');
    await press(page, 'add-quality');
    await page.keyboard.type('station.flow');
    await page.keyboard.press('Enter');
    await settled(page);
    expect(site.read(FILE)).toContain('data-iron-quality="station.flow"');

    await choose(page, [13]);
    await page.getByTestId('command-value').focus();
    await page.keyboard.press('ArrowDown');
    await settled(page);
    expect(site.read(FILE)).toContain('data-iron-command="pump_1.run" data-iron-command-value="false">\n    <rect x="360"');

    await choose(page, [1], [11]);
    const unaligned = site.read(FILE);
    await arrange(page, 'align', 'Align top edges', true);
    await settled(page);
    expect(site.read(FILE)).toContain('data-iron-format="%.1f bar" x="420" y="');
    expect(site.read(FILE)).not.toBe(unaligned);
    await page.getByTestId('editor-page').focus();
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('inspector-title')).toHaveText('Page');
    await undoAll(page, site, original);
  } finally {
    await site.stop();
  }
});

test('REQ-VIS-026: a rectangle is brought to a chosen position and size by keys only, and a tag element is placed and moved to a chosen point', async ({ page }) => {
  const site = await pumpStation();
  try {
    await openEditor(page, site);
    const before = site.read(FILE);
    await press(page, 'insert-rect');
    await settled(page);
    const created = site.read(FILE);
    expect(created).toMatch(/<rect x="\d+" y="\d+" width="80" height="40" fill="none" stroke="currentColor" stroke-width="2"\/>\n<\/svg>/);
    expect(created.replace(/  <rect x="\d+" y="\d+" width="80" height="40" fill="none" stroke="currentColor" stroke-width="2"\/>\n/, '')).toBe(before);
    for (const [field, value] of [['x', '100'], ['y', '60'], ['width', '120'], ['height', '50']] as const) {
      await page.getByTestId(`field-${field}`).focus();
      await page.keyboard.press('ControlOrMeta+a');
      await page.keyboard.type(value);
      await page.keyboard.press('Enter');
      await settled(page);
    }
    expect(site.read(FILE)).toBe(before.replace('</svg>', '  <rect x="100" y="60" width="120" height="50" fill="none" stroke="currentColor" stroke-width="2"/>\n</svg>'));
    await page.getByTestId('editor-page').focus();
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowDown');
    await settled(page);
    await page.keyboard.press('Shift+ArrowRight');
    await settled(page);
    expect(site.read(FILE)).toContain('<rect x="210" y="70" width="120" height="50" fill="none" stroke="currentColor" stroke-width="2"/>');

    await page.keyboard.press('Escape');
    await press(page, 'left-tab-tags');
    await page.getByTestId('tags-search').focus();
    await page.keyboard.type('station.flow');
    await page.keyboard.press('Enter');
    await settled(page);
    const placed = site.read(FILE);
    const label = /<text x="(\d+)" y="(\d+)">Flow/.exec(placed);
    expect(label, 'the tag element is placed with its label').not.toBeNull();
    const [left, top] = [Number(label?.[1]), Number(label?.[2]) - 14];
    await page.getByTestId('field-left').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('200');
    await page.keyboard.press('Enter');
    await settled(page);
    await page.getByTestId('field-top').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('100');
    await page.keyboard.press('Enter');
    await settled(page);
    expect(site.read(FILE)).toContain(`<g id="station_flow" transform="translate(${200 - left} ${100 - top})"`);
    await expect(page.getByTestId('field-left')).toHaveValue('200');
    await expect(page.getByTestId('field-top')).toHaveValue('100');
  } finally {
    await site.stop();
  }
});

test('REQ-VIS-026: a multi-selection is built from the element tree by keys: Shift+arrow extends it one element at a time and back, Ctrl+A takes every element', async ({ page }) => {
  const site = await pumpStation();
  try {
    await openEditor(page, site);
    await page.getByTestId('element-tree').focus();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await expect(page.getByTestId('status-selection')).toHaveAttribute('data-count', '1');
    await page.keyboard.press('Shift+ArrowDown');
    await page.keyboard.press('Shift+ArrowDown');
    await expect(page.getByTestId('status-selection')).toHaveAttribute('data-count', '3');
    await expect(page.getByTestId('element-tree').locator('[aria-selected="true"]')).toHaveCount(3);
    await page.keyboard.press('Shift+ArrowUp');
    await expect(page.getByTestId('status-selection')).toHaveAttribute('data-count', '2');
    await page.keyboard.press('Shift+ArrowDown');
    await page.keyboard.press('Shift+ArrowDown');
    await expect(page.getByTestId('status-selection')).toHaveAttribute('data-count', '4');
    await page.keyboard.press('ControlOrMeta+a');
    await expect(page.getByTestId('status-selection')).toHaveAttribute('data-count', '14');
  } finally {
    await site.stop();
  }
});
