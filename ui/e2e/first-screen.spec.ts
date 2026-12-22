import { expect, test } from '@playwright/test';
import { newProject, runDev } from './devsite';

test('REQ-CLI-040: the first screen of a new blank project shows its one tag live', async ({ page }) => {
  const dev = await runDev(newProject('blank'));
  try {
    await page.goto(dev.base);
    await expect(page.getByTestId('overview')).toBeVisible();
    await expect(page.getByTestId('value-site.temperature')).toHaveText(/\d/, { timeout: 30_000 });
  } finally {
    await dev.stop();
  }
});
