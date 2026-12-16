import { expect, test } from '@playwright/test';

const plantState = '[data-testid^="tag-"], [data-testid^="value-"], [data-testid="mimic"], [data-testid="alarm-banner"], [data-testid^="alarm-"], [data-testid="connection"]';
const operatorRoutes = ['#/overview', '#/area/zone_1', '#/mimics', '#/trends', '#/alarms', '#/commands'];

test('REQ-VIS-027: the login page shows no plant state, so its accent is not on an operator screen', async ({ page }) => {
  await page.route('**/api/v1/session', (route) => route.fulfill({ status: 401, body: '{}' }));
  await page.goto('/');
  await expect(page.getByTestId('login')).toBeVisible();
  await expect(page.locator(plantState)).toHaveCount(0);
});

for (const colorScheme of ['light', 'dark'] as const) {
  for (const route of operatorRoutes) {
    test(`REQ-VIS-027: ${route} shows plant state, carries no engineering scope and no accent-coloured element (${colorScheme})`, async ({ page }) => {
      await page.emulateMedia({ colorScheme });
      await page.goto(`/${route}`);
      await expect(page.locator(plantState).first()).toBeVisible({ timeout: 20_000 });
      await expect(page.locator('[data-chrome="engineering"]')).toHaveCount(0);
      await page.mouse.move(0, 0);
      const accented = await page.evaluate(() => {
        const probe = document.createElement('i');
        document.body.append(probe);
        const resolve = (value: string) => {
          probe.style.color = value;
          return getComputedStyle(probe).color;
        };
        const blues = new Set(['--blue-30', '--blue-40', '--blue-50', '--blue-60', '--blue-60-hover', '--blue-70', '--blue-80'].map((token) => resolve(`var(${token})`)));
        probe.remove();
        const found: string[] = [];
        for (const element of document.querySelectorAll('body *')) {
          if (element.closest('.mimic')) continue;
          const style = getComputedStyle(element);
          const shown = [style.color, style.backgroundColor, style.borderTopColor, style.borderLeftColor, style.outlineColor];
          for (const color of shown) if (blues.has(color)) found.push(`${element.tagName.toLowerCase()}.${String(element.className)}: ${color}`);
        }
        return found;
      });
      expect(accented).toEqual([]);
    });
  }
}
