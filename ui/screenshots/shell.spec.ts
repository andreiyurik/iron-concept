import { expect, test } from '@playwright/test';
import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { alarmOf, injectMessages } from '../e2e/inject';
import { bothThemes } from './themes';

const out = resolve(process.env.IRON_SCREENSHOTS ?? '../docs/assets/screenshots');
const warmupMs = Number(process.env.IRON_SHELL_WARMUP_S ?? '40') * 1000;

const raised = [
  { ...alarmOf('zone_1.co2', 'very_high', 1, true), message: 'Zone 1 CO2 very high — ventilate now' },
  { ...alarmOf('zone_1.air_temperature', 'high', 2, true), message: 'Zone 1 air temperature high — check vent' },
  { ...alarmOf('zone_2.humidity', 'low', 3, true), message: 'Zone 2 humidity low' },
  { ...alarmOf('site.water_tank_level', 'low', 4, false), message: 'Water tank level low' },
  { ...alarmOf('zone_2.soil_moisture_tray_a', 'low', 2, false), message: 'Seedling tray A drying out' },
];

test('the operator shell at 1600 × 900: the overview, an area with live values, and the alarm summary, in both themes', async ({ page }) => {
  test.setTimeout(warmupMs + 120_000);
  mkdirSync(out, { recursive: true });
  await injectMessages(page, (message) => {
    if (message.type === 'snapshot') return { ...message, alarms: raised };
    return message.type === 'alarm' ? null : message;
  });
  await page.setViewportSize({ width: 1600, height: 900 });
  await page.goto('/#/area/zone_1');
  await expect(page.getByTestId('connection')).toHaveText('live', { timeout: 20_000 });
  await page.waitForTimeout(warmupMs);
  await bothThemes(page, page.locator('body'), out, 'operator-area');

  await page.getByTestId('nav-overview').click();
  await expect(page.getByTestId('overview')).toBeVisible();
  await bothThemes(page, page.locator('body'), out, 'operator-overview');

  await page.getByTestId('nav-alarms').click();
  await expect(page.locator('[data-testid="alarm-list"] tbody tr')).toHaveCount(raised.length);
  await bothThemes(page, page.locator('body'), out, 'operator-alarms');
});
