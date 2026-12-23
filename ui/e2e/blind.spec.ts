import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { expect, type Locator, type Page, test } from '@playwright/test';
import { copyExample, type DevSite, runDev } from './devsite';

const NOTICED_WITHIN_MS = 10_000;
const CLOSED_WITHIN_MS = 5_000;
const BACK_WITHIN_MS = 30_000;
const vent = 'site.vent_setpoint';
const tank = 'site.water_tank_level';
const tankAlarm = `${tank}/low`;
const quiet = ['site.outdoor_temperature=step:10:10:1s', `${tank}=step:70:70:1s`, 'zone_1.air_temperature=step:22:22:1s'];
const tankLow = ['site.outdoor_temperature=step:10:10:1s', `${tank}=step:12:12:1s`, 'zone_1.air_temperature=step:22:22:1s'];
const SPINS = 'data-iron-tag="site.irrigation_pump_running" data-iron-animate-true="spin"';
const shots = process.env.IRON_BLIND_SHOTS;

let site: DevSite;

function set(generators: string[]): string[] {
  return generators.flatMap((g) => ['--set', g]);
}

async function start(generators: string[]): Promise<void> {
  const project = copyExample('greenhouse');
  mkdirSync(join(project, 'config/mimics'), { recursive: true });
  const mimic = readFileSync(resolve('e2e/fixtures/overview.svg'), 'utf8');
  const spinning = mimic.replace('</svg>', `<circle id="blind-pump" ${SPINS} cx="60" cy="380" r="12"/></svg>`);
  writeFileSync(join(project, 'config/mimics/overview.svg'), spinning);
  site = await runDev(project, set(generators));
}

async function open(page: Page, route: string): Promise<void> {
  await page.goto(`${site.base}/#/${route}`);
  await expect(page.getByTestId('connection')).toContainText('live', { timeout: 20_000 });
  await expect(page.getByTestId('blind')).toHaveCount(0);
}

async function shot(page: Page, name: string): Promise<void> {
  if (shots) await page.screenshot({ path: join(shots, `${name}.png`) });
}

function commandPosts(page: Page): string[] {
  const sent: string[] = [];
  page.on('request', (request) => {
    if (request.method() === 'POST' && request.url().endsWith('/api/v1/commands')) sent.push(request.postData() ?? '');
  });
  return sent;
}

async function askForVent(page: Page, value: string): Promise<Locator> {
  const control = page.getByTestId(`command-${vent}`);
  await control.getByTestId('setpoint-input').fill(value);
  await control.getByTestId('send-button').click();
  await expect(control.getByTestId('confirm-step')).toBeVisible();
  return control;
}

async function expectBlindEverywhere(page: Page): Promise<void> {
  await expect(page.getByTestId('last-known')).toHaveText(/^\d\d:\d\d:\d\d$/);
  await expect(page.getByTestId('alarm-banner')).toContainText('Alarms not known');
  await expect(page.getByTestId('clock-trust')).toHaveCount(0);
  await expect(page.getByTestId('overview-site')).toContainText('not known');

  await page.getByTestId('nav-area-zone_1').click();
  const card = page.getByTestId('tag-zone_1.air_temperature');
  await expect(card.getByTestId('quality-zone_1.air_temperature')).toHaveText('UNCERTAIN');
  await expect(card).toContainText('22');
  await card.getByRole('button').click();
  await expect(page.getByTestId('faceplate-quality')).toHaveText('UNCERTAIN');
  await expect(page.getByTestId('faceplate').getByTestId('not-current').first()).toContainText('NOT CURRENT');
  await expect(page.getByTestId('faceplate-alarms')).toContainText('Not known');
  await expect(page.getByTestId('faceplate-alarms')).not.toContainText('Normal');
  await shot(page, 'area-faceplate-blind');

  await page.getByTestId('nav-alarms').click();
  await expect(page.getByTestId('alarm-list')).toContainText('Alarms not known');
  await expect(page.locator('body')).not.toContainText('No outstanding alarms');

  await page.getByTestId('nav-commands').click();
  await expect(page.locator('main').getByTestId('not-current')).toBeVisible();
}

test.afterEach(async () => {
  site.signal('SIGCONT');
  await site.stop();
});

test('REQ-VIS-045: a server that freezes without closing anything is noticed, marked on every screen, and picked up again', async ({ page }) => {
  await start(quiet);
  await open(page, 'overview');
  await expect(page.getByTestId('alarm-banner')).toContainText('No outstanding alarms');
  await shot(page, 'overview-live');
  site.signal('SIGSTOP');
  await expect(page.getByTestId('blind')).toBeVisible({ timeout: NOTICED_WITHIN_MS });
  await shot(page, 'overview-blind');
  await expectBlindEverywhere(page);
  site.signal('SIGCONT');
  await expect(page.getByTestId('blind')).toHaveCount(0, { timeout: BACK_WITHIN_MS });
  await expect(page.getByTestId('not-current')).toHaveCount(0);
  await expect(page.getByTestId('alarm-banner')).toContainText('No outstanding alarms');
});

test('REQ-VIS-045: a killed server is marked at once on a mimic and a trend, and nothing keeps moving', async ({ page }) => {
  await start([...quiet, 'site.irrigation_pump_running=step:true:true:1s']);
  await open(page, 'mimics');
  await expect(page.locator('main [data-quality="GOOD"]').first()).toBeAttached({ timeout: 20_000 });
  const moving = () =>
    page.locator('main svg').evaluateAll((drawings) => drawings.flatMap((d) => d.getAnimations({ subtree: true })).length);
  await expect.poll(moving).toBeGreaterThan(0);
  const trend = await page.context().newPage();
  await open(trend, `trends/${tank}`);
  await expect(trend.locator('.uplot')).toBeVisible();
  await shot(page, 'mimic-live');
  site.signal('SIGKILL');
  await expect(page.getByTestId('blind')).toBeVisible({ timeout: CLOSED_WITHIN_MS });
  await expect(page.locator('main [data-quality="GOOD"]')).toHaveCount(0);
  await expect(page.locator('main [data-quality="UNCERTAIN"]').first()).toBeAttached();
  await expect(page.locator('main').getByTestId('not-current')).toBeVisible();
  await expect(page.getByTestId('mimic-refusal')).toContainText('nothing can be sent');
  expect(await moving()).toBe(0);
  await shot(page, 'mimic-blind');
  await expect(trend.locator('main').getByTestId('not-current').first()).toBeVisible();
  const drawn = () => trend.locator('.uplot canvas').evaluate((canvas) => (canvas as HTMLCanvasElement).toDataURL());
  const before = await drawn();
  await trend.waitForTimeout(3_000);
  expect((await drawn()) === before, 'a blind trend does not draw on').toBe(true);
  await shot(trend, 'trend-blind');
});

test('REQ-VIS-045: a server that comes back with another state replaces everything the page showed', async ({ page }) => {
  await start(quiet);
  await open(page, 'area/site/all');
  const value = page.getByTestId(`value-${tank}`);
  await expect(value).toHaveText('70');
  await expect(page.getByTestId('alarm-banner')).toContainText('No outstanding alarms');
  site.signal('SIGKILL');
  await expect(page.getByTestId('blind')).toBeVisible({ timeout: CLOSED_WITHIN_MS });
  site = await site.restart(set(tankLow));
  await expect(page.getByTestId('blind')).toHaveCount(0, { timeout: BACK_WITHIN_MS });
  await expect(value).toHaveText('12');
  await expect(page.getByTestId(`quality-${tank}`)).toHaveCount(0);
  await expect(page.getByTestId('alarm-banner')).toContainText('Water tank low', { timeout: 20_000 });
  await page.getByTestId('nav-alarms').click();
  await expect(page.getByTestId(`alarm-${tankAlarm}`)).toBeVisible();
});

test('REQ-VIS-045: the page reacts at once when the browser goes offline, and at once when it is back', async ({ page, context }) => {
  await start(quiet);
  await open(page, 'overview');
  await context.setOffline(true);
  await expect(page.getByTestId('blind')).toBeVisible({ timeout: CLOSED_WITHIN_MS });
  await context.setOffline(false);
  await expect(page.getByTestId('blind')).toHaveCount(0, { timeout: 5_000 });
});

test('REQ-VIS-045: a tablet that slept does not show the evening as the morning', async ({ page }) => {
  await start(quiet);
  await page.clock.install();
  await open(page, 'overview');
  const before = await page.evaluate(() => new Date().toLocaleDateString('en-CA'));
  site.signal('SIGSTOP');
  await page.clock.fastForward('26:00:00');
  await expect(page.getByTestId('blind')).toBeVisible({ timeout: CLOSED_WITHIN_MS });
  await expect(page.getByTestId('last-known')).toContainText(before);
});

test('REQ-VIS-046: a command on its way when the link is lost reads as unknown and is never sent again by the page', async ({ page }) => {
  await start(quiet);
  const sent = commandPosts(page);
  await open(page, 'commands');
  const control = await askForVent(page, '40');
  site.signal('SIGSTOP');
  await control.getByTestId('confirm-button').click();
  await expect(control.getByTestId('command-error')).toContainText('outcome is unknown', { timeout: NOTICED_WITHIN_MS });
  await expect(page.getByTestId('blind')).toBeVisible();
  await expect(control.getByTestId('confirm-button')).toBeDisabled();
  await shot(page, 'command-blind');
  site.signal('SIGCONT');
  await expect(page.getByTestId('blind')).toHaveCount(0, { timeout: BACK_WITHIN_MS });
  await expect(control.getByTestId('command-error')).toContainText('outcome is unknown');
  await page.waitForTimeout(5_000);
  expect(sent).toHaveLength(1);
  expect(await page.locator(`[data-testid="journal-row"][data-command="${vent}"]`).count()).toBeLessThanOrEqual(1);
  await shot(page, 'command-back');
});

test('REQ-VIS-046: a command the server took and never finished telling about reads as unknown until the journal is read again', async ({ page }) => {
  await start(quiet);
  const sent = commandPosts(page);
  await open(page, 'commands');
  const control = await askForVent(page, '100');
  await control.getByTestId('confirm-button').click();
  const state = control.getByTestId('command-state');
  await expect(state).toHaveAttribute('data-state', /^(ISSUED|DELIVERED|EXECUTED)$/);
  site.signal('SIGKILL');
  await expect(state).toContainText('outcome unknown while the connection is lost', { timeout: CLOSED_WITHIN_MS });
  await expect(control.getByTestId('send-button')).toBeDisabled();
  await expect(control.getByTestId('manual-button')).toBeDisabled();
  site = await site.restart(set(quiet));
  await expect(page.getByTestId('blind')).toHaveCount(0, { timeout: BACK_WITHIN_MS });
  await expect(state).toHaveAttribute('data-state', 'FAILED');
  await expect(state).toContainText('outcome unknown');
  expect(sent).toHaveLength(1);
});

async function tabTo(page: Page, target: Locator): Promise<void> {
  await expect(target).toBeVisible({ timeout: 20_000 });
  for (let presses = 0; presses < 150; presses++) {
    if (await target.evaluate((e) => e === document.activeElement)) return;
    await page.keyboard.press('Tab');
  }
  throw new Error(`Tab never reached ${String(target)}`);
}

async function press(page: Page, target: Locator, key = 'Enter'): Promise<void> {
  await tabTo(page, target);
  await page.keyboard.press(key);
}

test('an operator reads a tag, acknowledges an alarm, and sends a command with the keyboard alone', async ({ page }) => {
  await start(tankLow);
  await open(page, 'overview');

  await press(page, page.getByTestId('nav-area-zone_1'));
  await press(page, page.getByTestId('tag-zone_1.air_temperature').getByRole('button'));
  await expect(page.getByTestId('faceplate')).toBeVisible();
  await press(page, page.getByTestId('faceplate-close'));
  await expect(page.getByTestId('faceplate')).toHaveCount(0);

  await press(page, page.getByTestId('alarm-banner-jump'));
  const acknowledge = page.getByTestId(`ack-${tankAlarm}`);
  await press(page, acknowledge);
  await expect(page.getByTestId(`alarm-state-${tankAlarm}`)).toHaveAttribute('data-state', 'ACK_ACTIVE');

  await press(page, page.getByTestId('nav-commands'));
  const control = page.getByTestId(`command-${vent}`);
  await tabTo(page, control.getByTestId('setpoint-input'));
  await page.keyboard.type('30');
  await press(page, control.getByTestId('send-button'));
  await press(page, control.getByTestId('confirm-button'), 'Space');
  await expect(control.getByTestId('command-state')).toHaveAttribute('data-state', /^(ISSUED|DELIVERED|EXECUTED|CONFIRMED)$/);
  await expect(page.locator(`[data-testid="journal-row"][data-command="${vent}"]`)).toHaveCount(1);
});
