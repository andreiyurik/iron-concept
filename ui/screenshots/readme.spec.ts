import { expect, type Page, test } from '@playwright/test';
import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { newProject, runDev } from '../e2e/devsite';
import { centre, choose, drawn, openEditor, pagePoint, PUMP, pumpStation, row, RUN_BUTTON, settled, showTags } from '../e2e/editor';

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

test('the mimic editor at 1600 × 900: one element selected, its binding table open, in both themes', async ({ page }) => {
  const site = await pumpStation();
  try {
    await page.setViewportSize({ width: 1600, height: 900 });
    await openEditor(page, site);
    await choose(page, PUMP);
    await page.getByTestId('editor-page').focus();
    await page.getByTestId('editor-page').blur();
    await page.waitForTimeout(1500);
    await shootBothThemes(page, 'editor-wide');
  } finally {
    await site.stop();
  }
});

test('the mimic editor arranging the pump station: a multi-selection with handles, guides while dragging, the context menu, zoomed in, in both themes', async ({ page }) => {
  const site = await pumpStation();
  try {
    await page.setViewportSize(desktop);
    await openEditor(page, site);
    await choose(page, [1], PUMP);
    await page.getByTestId('editor-page').focus();
    await page.getByTestId('editor-page').blur();
    await page.waitForTimeout(800);
    await shootBothThemes(page, 'editor-select');

    await choose(page, PUMP);
    const from = await centre(drawn(page, PUMP));
    const scale = Number(await page.getByTestId('editor-page').getAttribute('data-zoom'));
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(from.x + 128 * scale, from.y - 20 * scale, { steps: 10 });
    await page.waitForTimeout(300);
    await shootBothThemes(page, 'editor-guides');
    await page.keyboard.press('Escape');
    await page.mouse.up();

    await page.mouse.click(from.x, from.y, { button: 'right' });
    await page.waitForTimeout(300);
    await shootBothThemes(page, 'editor-menu');
    await page.keyboard.press('Escape');

    await choose(page, RUN_BUTTON);
    const run = await centre(drawn(page, RUN_BUTTON).locator('text'));
    await page.mouse.move(run.x, run.y);
    await page.keyboard.down('Control');
    for (let i = 0; i < 4; i++) await page.mouse.wheel(0, -120);
    await page.keyboard.up('Control');
    await page.waitForTimeout(500);
    await shootBothThemes(page, 'editor-zoom');
  } finally {
    await site.stop();
  }
});

async function quiet(page: Page): Promise<void> {
  await page.getByTestId('editor-page').focus();
  await page.getByTestId('editor-page').blur();
  await page.waitForTimeout(1200);
}

async function dropTag(page: Page, tag: string, x: number, y: number): Promise<void> {
  await showTags(page);
  const stage = await page.getByTestId('editor-page').boundingBox();
  const at = await pagePoint(page, x, y);
  if (!stage) throw new Error('the page is not drawn');
  await page.getByTestId('tags-list').locator(`[data-tag="${tag}"]`).dragTo(page.getByTestId('editor-page'), { targetPosition: { x: at.x - stage.x, y: at.y - stage.y } });
  await settled(page);
}

test('the mimic editor’s binding table: a bool state, a value text with its format, a colour map, a command, in both themes', async ({ page }) => {
  const site = await pumpStation();
  try {
    await page.setViewportSize(desktop);
    await openEditor(page, site);
    await choose(page, PUMP);
    await page.getByTestId('add-animate').click();
    await settled(page);
    await quiet(page);
    await shootBothThemes(page, 'editor-bool');
    await choose(page, [11]);
    await quiet(page);
    await shootBothThemes(page, 'editor-format');
    await page.getByTestId('add-color-map').click();
    await settled(page);
    await page.getByTestId('stop-add').click();
    await settled(page);
    await page.getByTestId('stop-value-1').fill('7');
    await page.getByTestId('stop-value-1').press('Tab');
    await settled(page);
    await quiet(page);
    await shootBothThemes(page, 'editor-colours');
    await choose(page, RUN_BUTTON);
    await quiet(page);
    await shootBothThemes(page, 'editor-command');
  } finally {
    await site.stop();
  }
});

test('the mimic editor after tags are dropped on empty page: a value text and a state indicator, each one bound group, in both themes', async ({ page }) => {
  const site = await pumpStation();
  try {
    await page.setViewportSize(desktop);
    await openEditor(page, site);
    await dropTag(page, 'station.flow', 340, 260);
    await dropTag(page, 'pump_1.running', 340, 280);
    await choose(page, [15]);
    await quiet(page);
    await shootBothThemes(page, 'editor-dropped-value');
    await choose(page, [16]);
    await quiet(page);
    await shootBothThemes(page, 'editor-dropped-state');
    await page.getByTestId('changes-toggle').click();
    await quiet(page);
    await shootBothThemes(page, 'editor-changes');
  } finally {
    await site.stop();
  }
});

test('the mimic editor on a project with no mimic: one clear action, in both themes', async ({ page }) => {
  const site = await runDev(newProject('greenhouse'));
  try {
    await page.setViewportSize(desktop);
    await page.goto(`${site.base}/#/mimics`);
    await page.getByTestId('mimic-new').click();
    await expect(page.getByTestId('new-mimic-name')).toHaveValue('site');
    await page.waitForTimeout(800);
    await shootBothThemes(page, 'editor-new');
    await page.getByTestId('new-mimic-create').click();
    await expect(page.getByTestId('editor')).toHaveAttribute('data-phase', 'ready', { timeout: 20_000 });
    await quiet(page);
    await shootBothThemes(page, 'editor-empty');
  } finally {
    await site.stop();
  }
});
