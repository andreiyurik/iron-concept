import { expect, test } from '@playwright/test';
import { resolve } from 'node:path';
import { copyExample, runDev } from '../e2e/devsite';
import { bothThemes } from './themes';

const dir = resolve(process.env.IRON_SCREENSHOTS ?? '../docs/assets/screenshots');

test('the kit gallery, both pages, in both themes', async ({ page }) => {
  test.setTimeout(120_000);
  const site = await runDev(copyExample('pump_station'));
  try {
    await page.setViewportSize({ width: 1500, height: 1200 });
    for (const [part, name] of [['', 'kit'], ['/layout', 'kit-layout']] as const) {
      await page.goto(`${site.base}/#/kit${part}`);
      const gallery = page.locator('[data-chrome="engineering"]');
      await expect(page.getByTestId('specimen').first()).toBeVisible({ timeout: 20_000 });
      const height = await gallery.evaluate((node) => node.scrollHeight);
      await page.setViewportSize({ width: 1500, height: height + 200 });
      await page.mouse.move(0, 0);
      await bothThemes(page, gallery, dir, name);
    }
  } finally {
    await site.stop();
  }
});
