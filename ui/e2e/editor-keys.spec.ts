import { expect, type Page, test } from '@playwright/test';
import type { DevSite } from './devsite';
import { choose, FILE, openEditor, PUMP, pumpStation, record, settled, undoAll } from './editor';

const TANK_WALL = [1];

let site: DevSite;
let original: string;

test.beforeEach(async () => {
  site = await pumpStation();
  original = site.read(FILE);
});

test.afterEach(async () => {
  await site.stop();
});

async function watchKeys(page: Page): Promise<void> {
  await page.evaluate(() => {
    const seen: [string, boolean][] = [];
    Object.assign(window, { seenKeys: seen });
    addEventListener('keydown', (e) => seen.push([e.key, e.defaultPrevented]));
  });
}

async function handled(page: Page, key: string): Promise<boolean> {
  const seen = (await page.evaluate(() => (window as unknown as { seenKeys: [string, boolean][] }).seenKeys)).filter(([k]) => k === key);
  return seen.length > 0 && seen.every(([, prevented]) => prevented);
}

async function region(page: Page): Promise<string | undefined> {
  return page.evaluate(() => document.activeElement?.closest<HTMLElement>('[data-region]')?.dataset.region);
}

test('the editor’s own keys reach the page: Ctrl+Enter toggles Edit and Run, F6 and Shift+F6 cycle the regions, Ctrl+S only confirms', async ({
  page,
}) => {
  const traffic = record(page);
  await openEditor(page, site);
  await watchKeys(page);

  await page.keyboard.press('ControlOrMeta+Enter');
  await expect(page.getByTestId('editor')).toHaveAttribute('data-mode', 'run');
  await expect(page.getByTestId('mode-run')).toHaveAttribute('aria-checked', 'true');
  await page.keyboard.press('ControlOrMeta+Enter');
  await expect(page.getByTestId('editor')).toHaveAttribute('data-mode', 'edit');
  expect(await handled(page, 'Enter')).toBe(true);

  await page.getByTestId('mode-edit').focus();
  const order = ['bar', 'objects', 'tree', 'tags', 'page', 'inspector', 'diagnostics', 'bar'];
  for (const expected of order.slice(1)) {
    await page.keyboard.press('F6');
    expect(await region(page)).toBe(expected);
  }
  for (const expected of [...order].reverse().slice(1)) {
    await page.keyboard.press('Shift+F6');
    expect(await region(page)).toBe(expected);
  }
  expect(await handled(page, 'F6')).toBe(true);

  await page.keyboard.press('ControlOrMeta+s');
  await expect(page.getByTestId('editor-notice')).toContainText('already written');
  expect(await handled(page, 's')).toBe(true);
  expect(traffic.edits).toEqual([]);
});

test('every built action has a key path: select in the tree, bind from the tag search, nudge, undo and redo, deselect', async ({ page }) => {
  await openEditor(page, site);
  await watchKeys(page);
  await page.getByTestId('mode-edit').focus();
  await page.keyboard.press('F6');
  expect(await region(page)).toBe('objects');
  await page.keyboard.press('F6');
  for (let i = 0; i < 8; i++) await page.keyboard.press('ArrowDown');
  await expect(page.getByTestId('inspector-address')).toHaveText('/7/0');

  await page.keyboard.press('F6');
  await page.keyboard.type('pump_1.fault');
  await page.keyboard.press('Enter');
  await expect.poll(() => site.read(FILE)).toContain('data-iron-tag="pump_1.fault" data-iron-class-true="state-on"');
  const bound = site.read(FILE);
  await expect(page.getByTestId('write-status')).toHaveText('All changes written');

  await page.keyboard.press('F6');
  expect(await region(page)).toBe('page');
  await page.keyboard.press('ArrowRight');
  await expect.poll(() => site.read(FILE)).toContain('cx="270"');
  const nudged = site.read(FILE);
  await page.keyboard.press('Shift+ArrowUp');
  await expect.poll(() => site.read(FILE)).toContain('cx="270" cy="120"');
  await expect(page.getByTestId('write-status')).toHaveText('All changes written');

  await page.keyboard.press('ControlOrMeta+z');
  await expect.poll(() => site.read(FILE)).toBe(nudged);
  await page.keyboard.press('ControlOrMeta+z');
  await expect.poll(() => site.read(FILE)).toBe(bound);
  await page.keyboard.press('ControlOrMeta+z');
  await expect.poll(() => site.read(FILE)).toBe(original);
  await page.keyboard.press('ControlOrMeta+y');
  await expect.poll(() => site.read(FILE)).toBe(bound);
  await page.keyboard.press('ControlOrMeta+Shift+z');
  await expect.poll(() => site.read(FILE)).toBe(nudged);
  expect(await handled(page, 'z')).toBe(true);
  expect(await handled(page, 'y')).toBe(true);
  expect(await handled(page, 'ArrowRight')).toBe(true);

  await page.keyboard.press('Escape');
  await expect(page.getByTestId('inspector-title')).toHaveText('Page');
});

test('REQ-VIS-023: the canvas keys reach the page and act: select all, duplicate, cut, copy, paste, delete, group, ungroup, order, rename, menu, zoom, grid, resize by key', async ({
  page,
}) => {
  const traffic = record(page);
  await openEditor(page, site);
  await watchKeys(page);
  const url = page.url();
  const stage = page.getByTestId('editor-page');
  const writes = () => traffic.writes().length;
  const pressed = async (key: string, wrote: boolean) => {
    const before = writes();
    await page.keyboard.press(key);
    await settled(page);
    if (wrote) await expect.poll(writes).toBe(before + 1);
    else expect(writes()).toBe(before);
  };

  await stage.focus();
  await page.keyboard.press('ControlOrMeta+a');
  await expect(page.getByTestId('status-selection')).toHaveAttribute('data-count', '14');
  await page.keyboard.press('Escape');
  await choose(page, PUMP);
  await stage.focus();
  await pressed('ControlOrMeta+d', true);
  await pressed('Delete', true);
  await choose(page, PUMP);
  await stage.focus();
  await pressed('ControlOrMeta+c', false);
  await pressed('ControlOrMeta+x', true);
  await pressed('ControlOrMeta+v', true);
  await pressed('Home', false);
  await pressed('End', true);
  await pressed('PageUp', true);
  await pressed('PageDown', true);
  await pressed('ControlOrMeta+g', true);
  await pressed('ControlOrMeta+Shift+g', true);
  await pressed('Alt+ArrowRight', true);
  await pressed('Alt+ArrowDown', true);
  expect(page.url(), 'Alt+arrows never navigate the browser').toBe(url);

  await expect(page.getByTestId('status-selection')).toHaveAttribute('data-count', '1');
  await page.keyboard.press('F2');
  await expect(page.getByTestId('rename-input')).toBeFocused();
  await page.keyboard.press('Escape');
  await stage.focus();
  await page.keyboard.press('Shift+F10');
  await expect(page.getByTestId('context-menu')).toBeVisible();
  await page.keyboard.press('Escape');
  await stage.focus();
  const zoom = async () => Number(await stage.getAttribute('data-zoom'));
  const fitted = await zoom();
  await page.keyboard.press('+');
  await expect.poll(zoom).toBeGreaterThan(fitted);
  await page.keyboard.press('-');
  await page.keyboard.press('-');
  await expect.poll(zoom).toBeLessThan(fitted);
  await page.keyboard.press('Shift+Digit0');
  await expect(page.getByTestId('zoom-readout')).toHaveText('100 %');
  await page.keyboard.press('Shift+Digit1');
  await expect.poll(zoom).toBe(fitted);
  await page.keyboard.press('#');
  await expect(page.getByTestId('editor-grid')).toHaveCount(0);
  await page.keyboard.press('#');
  await expect(page.getByTestId('editor-grid')).toHaveCount(1);

  for (const key of ['a', 'd', 'c', 'x', 'v', 'g', 'Delete', 'Home', 'End', 'PageUp', 'PageDown', 'F2', 'F10', '+', '-', ')', '!', '#', 'ArrowRight', 'ArrowDown']) {
    expect(await handled(page, key), key).toBe(true);
  }
  await undoAll(page, site, original);
});

test('a fast burst of mixed key actions is applied in order, each on what the one before left: the same file as the same keys pressed one by one', async ({ page }) => {
  const traffic = record(page);
  await openEditor(page, site);
  const keys = ['ArrowRight', 'ControlOrMeta+d', 'ArrowDown', 'Alt+ArrowRight', 'Alt+ArrowRight', 'PageUp', 'ControlOrMeta+g', 'ArrowLeft', 'ControlOrMeta+Shift+g', 'Home', 'ControlOrMeta+c', 'ControlOrMeta+v', 'Alt+ArrowDown', 'Delete', 'ArrowUp'];
  const run = async (wait: boolean) => {
    await choose(page, TANK_WALL);
    await page.getByTestId('editor-page').focus();
    for (const key of keys) {
      await page.keyboard.press(key);
      if (wait) await settled(page);
    }
    await settled(page);
    return site.read(FILE);
  };
  const burst = await run(false);
  const sent = traffic.writes().length;
  const shown = traffic.writes().map((w) => w.edits.map((e) => `${e.op} ${e.attribute ?? ''} ${String(e.element ?? '')}`).join(','));
  await expect(page.getByTestId('editor-notice')).toHaveCount(0);
  await undoAll(page, site, original);
  traffic.edits.length = 0;
  const slow = await run(true);
  expect(burst).toBe(slow);
  expect(sent, `no press was dropped or merged: ${JSON.stringify(shown)}`).toBe(traffic.writes().length);
  expect(sent, 'every press but the copy, and the last arrow, which pans once nothing is selected').toBe(keys.length - 2);
  await undoAll(page, site, original);
});
