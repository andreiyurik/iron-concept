import { expect, type Page, test } from '@playwright/test';
import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';

const out = resolve(process.env.IRON_SCREENSHOTS ?? '../docs/assets/screenshots');
const warmupMs = Number(process.env.IRON_SCREENSHOT_WARMUP_S ?? '360') * 1000;
const vent = 'site.vent_setpoint';
const rule = `${vent}.zone_1_hot`;
const desktop = { width: 1400, height: 1000 };
const zone1HotFiresWithinMs = 120_000;
const afterWarmupMs = 240_000;

async function shoot(page: Page, name: string): Promise<void> {
  await page.screenshot({ path: `${out}/${name}.png`, animations: 'disabled' });
}

test.beforeAll(() => mkdirSync(out, { recursive: true }));

test('login', async ({ page }) => {
  await page.setViewportSize({ width: 960, height: 640 });
  await page.route('**/api/v1/session', (route) => route.fulfill({ status: 401, body: '{}' }));
  await page.goto('/');
  await expect(page.getByTestId('login')).toBeVisible();
  await shoot(page, 'login');
});

test('overview, alarms, and commands of the greenhouse on the simulator', async ({ page }) => {
  test.setTimeout(warmupMs + afterWarmupMs);
  await page.setViewportSize(desktop);
  await page.goto('/');
  await expect(page.getByTestId('connection')).toHaveText('live', { timeout: 20_000 });
  await page.waitForTimeout(warmupMs);
  const alarms = page.getByTestId('alarm-list');
  await expect(alarms.locator('tbody tr').first()).toBeVisible({ timeout: zone1HotFiresWithinMs });

  await shoot(page, 'overview');
  await alarms.screenshot({ path: `${out}/alarms.png`, animations: 'disabled' });

  await page.emulateMedia({ colorScheme: 'dark' });
  await shoot(page, 'overview-dark');
  await page.emulateMedia({ colorScheme: 'light' });

  const panel = page.getByTestId('command-panel');
  await page.getByTestId(`rule-${rule}`).getByRole('button', { name: 'Disable' }).click();
  await expect(page.locator(`[data-testid="manual-scope"][data-scope="${rule}"]`)).toBeVisible();
  const control = page.getByTestId(`command-${vent}`);
  await control.getByTestId('setpoint-input').fill('35');
  await control.getByTestId('send-button').click();
  await control.getByTestId('confirm-button').click();
  await expect(control.getByTestId('command-state')).toHaveAttribute('data-state', 'CONFIRMED', { timeout: 60_000 });
  await panel.screenshot({ path: `${out}/commands.png`, animations: 'disabled' });

  await page.setViewportSize({ width: 820, height: 1180 });
  await page.evaluate(() => window.scrollTo(0, 0));
  await shoot(page, 'tablet');
});
