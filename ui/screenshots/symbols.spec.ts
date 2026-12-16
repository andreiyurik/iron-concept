import { expect, type Locator, type Page, test } from '@playwright/test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { copyExample, type DevSite, runDev } from '../e2e/devsite';
import { contactSheet, demoStation, SHEET_TAGS } from '../e2e/symbols';

const shots = process.env.IRON_SCREENSHOTS;
const sheetDir = resolve(shots ?? '../docs/assets');
const demoDir = resolve(shots ?? '../docs/assets/screenshots');
const sheetWidth = 1480;
const demoWidth = 1200;

function viewBoxOf(svg: string): [number, number] {
  const [, , w, h] = (/viewBox="([^"]+)"/.exec(svg)?.[1] ?? '').split(' ').map(Number);
  return [w, h];
}

async function drawnAt(page: Page, site: DevSite, name: string, svg: string, width: number): Promise<Locator> {
  const [w, h] = viewBoxOf(svg);
  await page.setViewportSize({ width: width + 400, height: Math.ceil((h * width) / w / 0.7) + 200 });
  await page.goto(`${site.base}/#/mimics/${name}`);
  const drawing = page.getByTestId('mimic').locator('svg');
  await expect(drawing).toBeVisible({ timeout: 20_000 });
  const measured = (await drawing.boundingBox())?.width ?? width;
  const viewport = page.viewportSize() ?? { width: 1400, height: 1000 };
  await page.setViewportSize({ width: Math.round(viewport.width + width - measured), height: viewport.height });
  await expect.poll(async () => Math.round((await drawing.boundingBox())?.width ?? 0)).toBe(width);
  return drawing;
}

async function bothThemes(page: Page, target: Locator, dir: string, name: string): Promise<void> {
  mkdirSync(dir, { recursive: true });
  for (const [scheme, suffix] of [['light', ''], ['dark', '-dark']] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await page.waitForTimeout(300);
    await target.screenshot({ path: join(dir, `${name}${suffix}.png`), animations: 'disabled' });
  }
  await page.emulateMedia({ colorScheme: 'light' });
}

test('the symbol library: a contact sheet of every symbol in its states, and a pump station drawn only from it, in both themes', async ({ page }) => {
  test.setTimeout(180_000);
  const project = copyExample('pump_station');
  const sheet = contactSheet(sheetWidth);
  const demo = demoStation();
  writeFileSync(join(project, 'config/tags/sheet.yaml'), SHEET_TAGS);
  writeFileSync(join(project, 'config/mimics/symbols.svg'), sheet);
  writeFileSync(join(project, 'config/mimics/symbols_demo.svg'), demo);
  const site = await runDev(project, ['--set', 'pump_1.running=step:true:true:0s']);
  try {
    const drawnSheet = await drawnAt(page, site, 'symbols', sheet, sheetWidth);
    await expect(drawnSheet.locator('text[data-quality="GOOD"]').first()).toHaveText(/4\.2|62/, { timeout: 20_000 });
    await page.waitForTimeout(1000);
    await bothThemes(page, page.getByTestId('mimic'), sheetDir, 'symbols');

    const drawnDemo = await drawnAt(page, site, 'symbols_demo', demo, demoWidth);
    await expect(drawnDemo.locator('text[data-quality="GOOD"]').first()).toBeVisible({ timeout: 20_000 });
    await page.waitForTimeout(8000);
    await bothThemes(page, page.getByTestId('mimic'), demoDir, 'symbols-demo');
  } finally {
    await site.stop();
  }
});
