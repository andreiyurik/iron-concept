import { expect, test } from '@playwright/test';
import { copyFileSync, mkdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { copyExample, runDev } from '../e2e/devsite';
import { bothThemes } from './themes';

const out = resolve(process.env.IRON_DASHBOARD_SCREENSHOTS ?? 'e2e-artifacts/dashboards');
const warmupMs = Number(process.env.IRON_SHELL_WARMUP_S ?? '40') * 1000;

const SITES = [
  { example: 'pump_station', screens: ['dashboard/pump_station', 'area/pump_1'] },
  { example: 'boiler', screens: ['area/boiler'] },
  { example: 'greenhouse', screens: ['dashboard/greenhouse'] },
];
const WIDTHS = [
  { name: 'desktop', width: 1280, height: 900 },
  { name: 'tablet', width: 820, height: 1180 },
];

for (const { example, screens } of SITES) {
  test(`the ${example} dashboard at desktop and tablet width in both themes`, async ({ page }) => {
    test.setTimeout(warmupMs + 120_000);
    const project = copyExample(example);
    if (example !== 'pump_station') {
      mkdirSync(join(project, 'config/dashboards'));
      copyFileSync(resolve(`e2e/fixtures/dashboards/${example}.yaml`), join(project, `config/dashboards/${example}.yaml`));
    }
    const site = await runDev(project);
    try {
      await page.goto(`${site.base}/#/${screens[0]}`);
      await expect(page.getByTestId('connection')).toContainText('live', { timeout: 20_000 });
      const start = page.getByTestId('button-pump_1.run');
      if (example === 'pump_station') {
        await start.getByTestId('ask-true').click();
        await start.getByRole('button', { name: 'Confirm' }).click();
      }
      await page.mouse.move(0, 0);
      await page.waitForTimeout(warmupMs);
      for (const screen of screens) {
        await page.goto(`${site.base}/#/${screen}`);
        for (const { name, width, height } of WIDTHS) {
          await page.setViewportSize({ width, height });
          await bothThemes(page, page.locator('body'), out, `${screen.replace('/', '-')}-${name}`);
        }
      }
    } finally {
      await site.stop();
    }
  });
}
