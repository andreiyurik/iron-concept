import { expect, type Page, test } from '@playwright/test';
import type { DevSite } from './devsite';
import { FILE, openEditor, pumpStation, record } from './editor';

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
  await expect(page.getByTestId('mode-run')).toHaveAttribute('aria-pressed', 'true');
  await page.keyboard.press('ControlOrMeta+Enter');
  await expect(page.getByTestId('editor')).toHaveAttribute('data-mode', 'edit');
  expect(await handled(page, 'Enter')).toBe(true);

  await page.getByTestId('mode-edit').focus();
  const order = ['bar', 'tree', 'tags', 'page', 'inspector', 'diagnostics', 'bar'];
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
  for (let i = 0; i < 7; i++) await page.keyboard.press('ArrowDown');
  await expect(page.getByTestId('inspector-address')).toHaveText('/7');

  await page.keyboard.press('F6');
  await page.keyboard.type('pump_1.fault');
  await page.keyboard.press('Enter');
  await expect.poll(() => site.read(FILE)).toContain('data-iron-tag="pump_1.fault" data-iron-class-true="fill-green-500"');
  const bound = site.read(FILE);
  await expect(page.getByTestId('write-status')).toHaveText('every change written');

  await page.keyboard.press('F6');
  expect(await region(page)).toBe('page');
  await page.keyboard.press('ArrowRight');
  await expect.poll(() => site.read(FILE)).toContain('cx="261"');
  const nudged = site.read(FILE);
  await page.keyboard.press('Shift+ArrowUp');
  await expect.poll(() => site.read(FILE)).toContain('cx="261" cy="210"');
  await expect(page.getByTestId('write-status')).toHaveText('every change written');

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
  await expect(page.getByTestId('inspector')).toContainText('Select an element');
});
