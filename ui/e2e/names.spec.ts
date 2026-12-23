import { expect, test } from '@playwright/test';
import { appendFileSync } from 'node:fs';
import { join } from 'node:path';
import { copyExample, type DevSite, runDev } from './devsite';

let site: DevSite;

test.beforeAll(async () => {
  const project = copyExample('pump_station');
  const pump = (name: string, title: string, base: number) => `  ${name}: { type: pump, title: ${title}, plc: ps_plc, base: ${base}, rated_current: 20 }\n`;
  appendFileSync(join(project, 'config/tags/pumps.yaml'), pump('pump_10', 'pump_10', 256) + pump('pump_11', 'pump_11', 512) + pump('pump_2', 'North pump', 1024));
  site = await runDev(project);
});

test.afterAll(async () => {
  await site.stop();
});

test('REQ-VIS-055: the navigation counts pump_2 before pump_10, and each area has one name on every screen', async ({ page }) => {
  await page.goto(`${site.base}/#/overview`);
  const names = ['Pump 1', 'North pump', 'Pump 10', 'Pump 11', 'Station'];
  await expect(page.locator('[data-testid^="nav-area-"]')).toHaveText(names, { timeout: 20_000 });
  await expect(page.locator('[data-testid^="overview-"] a')).toHaveText(names);
  for (const [area, name] of [['pump_10', 'Pump 10'], ['pump_2', 'North pump']]) {
    await page.getByTestId(`nav-area-${area}`).click();
    await expect(page.getByTestId(`dashboard-${area}`).getByRole('heading', { level: 2 })).toHaveText(name);
    await page.getByTestId('all-tags').click();
    await expect(page.getByTestId(`area-${area}`).getByRole('heading', { name, exact: true })).toBeVisible();
  }
  await page.goto(`${site.base}/#/trends`);
  await expect(page.getByTestId('trend-screen').locator('legend')).toHaveText(names);
});
