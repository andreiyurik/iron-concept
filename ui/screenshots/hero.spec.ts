import { expect, type Page, test } from '@playwright/test';
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { copyExample, newProject, runDev } from '../e2e/devsite';
import { demoStation, SHEET_TAGS } from '../e2e/symbols';

const out = resolve(process.env.IRON_SCREENSHOTS ?? '../docs/assets/screenshots');
const warmupMs = Number(process.env.IRON_SCREENSHOT_WARMUP_S ?? '600') * 1000;
const viewport = { width: 1600, height: 900 };
const operatorViewport = { width: 1280, height: 720 };
const pens = ['zone_1.air_temperature', 'zone_1.humidity', 'zone_1.vpd', 'site.outdoor_temperature'];

const stationSimulation = [
  'pump_1.running=step:true:true:0s',
  'pump_1.motor_current=walk:18:0.4:15:21',
  'station.tank_level=sine:48:66:70s',
  'station.discharge_pressure=walk:5.3:0.15:4.6:6',
  'station.flow=walk:120:2.5:104:134',
];

const greenhouseSimulation = [
  'zone_1.air_temperature=sine:25:39:150s',
  'zone_1.humidity=walk:74:1.2:62:86',
  'zone_1.co2=walk:1530:25:1510:1650',
  'zone_1.soil_moisture_bed_a=sine:34:52:170s',
  'zone_1.soil_moisture_bed_b=walk:44:0.8:32:58',
  'zone_2.air_temperature=sine:21:29:190s',
  'zone_2.humidity=walk:66:1:52:82',
  'zone_2.soil_moisture_tray_a=walk:31:0.7:27:34',
  'zone_2.soil_moisture_tray_b=walk:47:0.8:40:58',
  'site.outdoor_temperature=sine:2:15:240s',
  'site.water_tank_level=walk:3.6:0.25:2.4:4.6',
  'site.irrigation_pump_running=cycle:40s:false:true',
];

function everySecondOrTwo(project: string): void {
  const dir = join(project, 'config/tags');
  for (const file of readdirSync(dir)) {
    const path = join(dir, file);
    writeFileSync(path, readFileSync(path, 'utf8').replace(/scan_rate: \d+s/g, 'scan_rate: 2s'));
  }
}

const sets = (generators: string[]) => generators.flatMap((g) => ['--set', g]);

async function both(page: Page, name: string): Promise<void> {
  for (const [scheme, suffix] of [['light', ''], ['dark', '-dark']] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await page.waitForTimeout(400);
    await page.screenshot({ path: `${out}/readme-${name}${suffix}.png`, animations: 'disabled' });
  }
  await page.emulateMedia({ colorScheme: 'light' });
}

async function idle(page: Page): Promise<void> {
  const size = page.viewportSize() ?? viewport;
  await page.mouse.move(size.width - 4, size.height - 4);
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.waitForTimeout(600);
}

test.beforeAll(() => mkdirSync(out, { recursive: true }));

test('the mimic editor on the pump station, in both themes', async ({ page }) => {
  test.setTimeout(240_000);
  const project = copyExample('pump_station');
  writeFileSync(join(project, 'config/tags/sheet.yaml'), SHEET_TAGS);
  writeFileSync(join(project, 'config/mimics/pump_station.svg'), demoStation());
  const site = await runDev(project, sets(stationSimulation));
  try {
    await page.setViewportSize(viewport);
    await page.goto(`${site.base}/#/edit/pump_station`);
    await expect(page.getByTestId('editor')).toHaveAttribute('data-phase', 'ready', { timeout: 20_000 });
    await expect(page.getByTestId('write-status')).toHaveText('All changes written');
    await page.getByRole('tab', { name: 'Objects' }).click();
    await page.waitForTimeout(Math.min(15_000, warmupMs));
    const pump = page.locator('[data-testid="editor-page"] .mimic svg [id^="pump-centrifugal"]').first();
    await pump.click();
    await expect(page.getByTestId('status-selection')).toHaveAttribute('data-count', '1');
    await idle(page);
    await both(page, 'editor');

  } finally {
    await site.stop();
  }
});

test.describe('operator screens, drawn at 1280 x 720 and shot at 1600 x 900', () => {
  test.use({ deviceScaleFactor: 1.25 });

  test('the Mimics screen on the pump station, in both themes', async ({ page }) => {
    test.setTimeout(120_000);
    const project = copyExample('pump_station');
    writeFileSync(join(project, 'config/mimics/pump_station.svg'), demoStation());
    const site = await runDev(project, sets(stationSimulation));
    try {
      await page.setViewportSize(operatorViewport);
      await page.goto(`${site.base}/#/mimics/pump_station`);
      await expect(page.getByTestId('mimic')).toBeVisible();
      await page.waitForTimeout(Math.min(20_000, warmupMs));
      await idle(page);
      await both(page, 'run');
    } finally {
      await site.stop();
    }
  });

  test('an area, the alarm summary and trends on the greenhouse, in both themes', async ({ page }) => {
    test.setTimeout(warmupMs + 240_000);
    const project = newProject('greenhouse');
    everySecondOrTwo(project);
    const site = await runDev(project, sets(greenhouseSimulation));
    try {
      await page.setViewportSize(operatorViewport);
      await page.goto(`${site.base}/#/area/zone_1`);
      await expect(page.getByTestId('connection')).toHaveText(/live$/, { timeout: 20_000 });
      await page.waitForTimeout(warmupMs);
      await idle(page);
      await both(page, 'area');

      await page.getByTestId('nav-alarms').click();
      await expect(page.locator('[data-testid="alarm-list"] tbody tr').first()).toBeVisible();
      await idle(page);
      await both(page, 'alarms');

      await page.goto(`${site.base}/#/trends/${encodeURIComponent(pens.join(','))}`);
      await expect(page.getByTestId('trend-chart')).toHaveAttribute('data-points', /^([3-9]|\d{2,})$/);
      await expect(page.getByTestId('trend-chart').locator('canvas')).toBeVisible();
      await page.waitForTimeout(3000);
      await idle(page);
      await both(page, 'trends');
    } finally {
      await site.stop();
    }
  });
});
