import { expect, type Page, test } from '@playwright/test';
import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { openEditor, PUMP, pumpStation, row } from '../e2e/editor';

const out = resolve(process.env.IRON_SCREENSHOTS ?? '../docs/assets/screenshots');
const warmupMs = Number(process.env.IRON_SCREENSHOT_WARMUP_S ?? '360') * 1000;
const vent = 'site.vent_setpoint';
const rule = `${vent}.zone_1_hot`;
const pens = ['zone_1.air_temperature', 'zone_1.humidity', 'zone_1.vpd', 'site.outdoor_temperature'];
const desktop = { width: 1400, height: 1000 };
const zone1HotFiresWithinMs = 120_000;
const afterWarmupMs = 240_000;

async function shoot(page: Page, name: string): Promise<void> {
  await page.screenshot({ path: `${out}/${name}.png`, animations: 'disabled' });
}

async function shootBothThemes(page: Page, name: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'light' });
  await shoot(page, name);
  await page.emulateMedia({ colorScheme: 'dark' });
  await shoot(page, `${name}-dark`);
  await page.emulateMedia({ colorScheme: 'light' });
}

test.beforeAll(() => mkdirSync(out, { recursive: true }));

test('login', async ({ page }) => {
  await page.setViewportSize({ width: 960, height: 640 });
  await page.route('**/api/v1/session', (route) => route.fulfill({ status: 401, body: '{}' }));
  await page.goto('/');
  await expect(page.getByTestId('login')).toBeVisible();
  await shoot(page, 'login');
});

test('every screen of the greenhouse on the simulator, in both themes', async ({ page }) => {
  test.setTimeout(warmupMs + afterWarmupMs);
  await page.setViewportSize(desktop);
  await page.goto('/#/area/zone_1');
  await expect(page.getByTestId('connection')).toHaveText('live', { timeout: 20_000 });
  await page.waitForTimeout(warmupMs);
  await expect(page.getByTestId('alarm-banner-newest')).toBeVisible({ timeout: zone1HotFiresWithinMs });

  await shootBothThemes(page, 'area');

  await page.getByTestId('nav-overview').click();
  await expect(page.getByTestId('overview')).toBeVisible();
  await shootBothThemes(page, 'overview');

  await page.getByTestId('nav-mimics').click();
  await expect(page.getByTestId('mimic').locator('#temperature')).toHaveText(/^\d+\.\d °C$/, { timeout: 20_000 });
  await shootBothThemes(page, 'mimics');

  await page.getByTestId('nav-alarms').click();
  await expect(page.locator('[data-testid="alarm-list"] tbody tr').first()).toBeVisible();
  await shootBothThemes(page, 'alarms');

  await page.goto(`/#/trends/${encodeURIComponent(pens.join(','))}`);
  await expect(page.getByTestId('trend-chart')).toHaveAttribute('data-points', /^([3-9]|\d{2,})$/);
  await expect(page.getByTestId('trend-chart').locator('canvas')).toBeVisible();
  await page.waitForTimeout(3000);
  await shootBothThemes(page, 'trends');

  await page.goto('/#/area/site');
  await page.getByTestId('tag-site.vent_position').getByRole('button', { name: 'Vent position' }).click();
  await expect(page.getByTestId(`command-${vent}`)).toBeVisible({ timeout: 20_000 });
  await shoot(page, 'faceplate');
  await page.getByTestId('faceplate-close').click();

  await page.getByTestId('nav-commands').click();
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
  await page.goto('/#/area/zone_1');
  await shoot(page, 'tablet');
});

test('the mimic editor on the pump station: Edit mode, the pump selected, one refused binding, in both themes', async ({ page }) => {
  const site = await pumpStation();
  try {
    await page.setViewportSize(desktop);
    await openEditor(page, site);
    await row(page, PUMP).click();
    await page.getByTestId('bind-control').click();
    await page.getByTestId('picker-search').fill('motor');
    await expect(page.getByTestId('picker-check')).toContainText('IRON-E114');
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('refused-mark')).toBeVisible();
    await page.getByTestId('editor-page').focus();
    await page.getByTestId('editor-page').blur();
    await page.waitForTimeout(1500);
    await shootBothThemes(page, 'editor');
  } finally {
    await site.stop();
  }
});
