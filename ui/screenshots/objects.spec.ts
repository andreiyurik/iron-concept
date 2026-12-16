import { expect, type Page, test } from '@playwright/test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { copyExample, runDev } from '../e2e/devsite';
import { FILE, settled } from '../e2e/editor';
import { demoStation, SHEET_TAGS } from '../e2e/symbols';

const out = resolve(process.env.IRON_SCREENSHOTS ?? '../docs/assets/screenshots');
const EMPTY = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 320" font-family="sans-serif" font-size="14">\n  <title>Pump station</title>\n</svg>\n';

async function both(page: Page, name: string): Promise<void> {
  for (const [scheme, suffix] of [['light', ''], ['dark', '-dark']] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await page.waitForTimeout(300);
    await page.screenshot({ path: `${out}/${name}${suffix}.png`, animations: 'disabled' });
  }
  await page.emulateMedia({ colorScheme: 'light' });
}

async function open(page: Page, base: string, name: string): Promise<void> {
  await page.goto(`${base}/#/edit/${name}`);
  await expect(page.getByTestId('editor')).toHaveAttribute('data-phase', 'ready', { timeout: 20_000 });
  await expect(page.getByTestId('write-status')).toHaveText('All changes written');
}

test('the Objects tab, a symbol being dragged, a placed pump with its slots, and a mimic assembled from the palette, in both themes', async ({ page }) => {
  test.setTimeout(240_000);
  mkdirSync(out, { recursive: true });
  const project = copyExample('pump_station');
  writeFileSync(join(project, 'config/tags/sheet.yaml'), SHEET_TAGS);
  writeFileSync(join(project, 'config/mimics/assembled.svg'), demoStation());
  const site = await runDev(project, ['--set', 'pump_1.running=step:true:true:0s']);
  try {
    site.write(FILE, EMPTY);
    await page.setViewportSize({ width: 1600, height: 900 });
    await open(page, site.base, 'pump_station');
    await page.getByRole('tab', { name: 'Objects' }).click();
    await page.waitForTimeout(500);
    await both(page, 'editor-objects');
    await page.getByTestId('objects-search').fill('valve');
    await page.waitForTimeout(300);
    await both(page, 'editor-objects-valve');
    await page.getByTestId('objects-search').fill('');

    const handle = await page.evaluateHandle(() => new DataTransfer());
    await page.getByTestId('symbol-pump-centrifugal').dispatchEvent('dragstart', { dataTransfer: handle });
    const stage = await page.getByTestId('editor-page').boundingBox();
    if (!stage) throw new Error('no page');
    await page.getByTestId('editor-page').dispatchEvent('dragover', { dataTransfer: handle, clientX: stage.x + stage.width / 2, clientY: stage.y + stage.height / 2 });
    await expect(page.getByTestId('symbol-ghost')).toBeVisible();
    await both(page, 'editor-objects-drag');
    await page.getByTestId('symbol-pump-centrifugal').dispatchEvent('dragend', { dataTransfer: handle });

    await page.getByTestId('symbol-pump-centrifugal').dblclick();
    await settled(page);
    await page.getByTestId('slot-state').click();
    await page.getByTestId('picker-search').fill('running');
    await page.keyboard.press('Enter');
    await settled(page);
    await page.getByTestId('editor-page').focus();
    await page.getByTestId('editor-page').blur();
    await page.waitForTimeout(800);
    await both(page, 'editor-objects-placed');

    await open(page, site.base, 'assembled');
    await page.getByRole('tab', { name: 'Objects' }).click();
    await page.getByTestId('editor-page').focus();
    await page.getByTestId('editor-page').blur();
    await page.waitForTimeout(3000);
    await both(page, 'editor-assembled');
  } finally {
    await site.stop();
  }
});
