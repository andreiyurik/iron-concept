import { connect } from 'node:net';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { expect, type Locator, type Page, type Route, test } from '@playwright/test';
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
const CLOSES = `<g id="vent-close" data-iron-command="${vent}" data-iron-command-value="0"><rect x="300" y="14" width="90" height="36" rx="6" fill="#f3f4f6" stroke="currentColor"/><text x="345" y="37" text-anchor="middle">VENT 0</text></g>`;
const shots = process.env.IRON_BLIND_SHOTS;

let site: DevSite;

function set(generators: string[]): string[] {
  return generators.flatMap((g) => ['--set', g]);
}

async function start(generators: string[]): Promise<void> {
  const project = copyExample('greenhouse');
  mkdirSync(join(project, 'config/mimics'), { recursive: true });
  const mimic = readFileSync(resolve('e2e/fixtures/overview.svg'), 'utf8');
  const spinning = mimic.replace('</svg>', `<circle id="blind-pump" ${SPINS} cx="60" cy="380" r="12"/>${CLOSES}</svg>`);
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
  await expect(page.getByTestId('blind')).toContainText('use the stop at the equipment');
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
  await page.waitForTimeout(5_000);
  expect(sent).toHaveLength(1);
  const journaled = await page.locator(`[data-testid="journal-row"][data-command="${vent}"]`).count();
  expect(journaled).toBeLessThanOrEqual(1);
  await expect(control.getByTestId('command-error')).toHaveCount(journaled === 1 ? 0 : 1);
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

async function loseAnswers(page: Page, reachesServer: boolean): Promise<void> {
  await page.route('**/api/v1/commands', async (route) => {
    if (route.request().method() !== 'POST') return route.continue();
    if (reachesServer) await route.fetch();
    return route.abort();
  });
}

test('REQ-VIS-046: pressing a mimic button again while its command has no answer makes no second command', async ({ page }) => {
  await start(quiet);
  const ids: string[] = [];
  await page.route('**/api/v1/commands', async (route) => {
    if (route.request().method() !== 'POST') return route.continue();
    ids.push(route.request().postDataJSON().request_id);
  });
  await open(page, 'mimics');
  const button = page.locator('#vent-open');
  await expect(button).toHaveClass(/iron-command(\s|$)/, { timeout: 20_000 });
  await button.click();
  await page.getByTestId('mimic-confirm-button').click();
  await expect.poll(() => ids.length).toBe(1);
  await expect(button).toHaveClass(/iron-command-refused/);
  await button.dispatchEvent('click');
  site.signal('SIGSTOP');
  await expect(page.getByTestId('mimic-command-error')).toContainText('outcome is unknown', { timeout: NOTICED_WITHIN_MS });
  site.signal('SIGCONT');
  await expect(page.getByTestId('blind')).toHaveCount(0, { timeout: BACK_WITHIN_MS });
  await button.click();
  await page.getByTestId('mimic-confirm-button').click();
  await expect.poll(() => ids.length).toBe(2);
  expect(new Set(ids).size).toBe(1);
});

test('REQ-VIS-046: an unknown outcome outlives Cancel, the next command, and a change of screen, and no older result stands in for it', async ({ page }) => {
  await start(quiet);
  await open(page, 'commands');
  await page.request.post(`${site.base}/api/v1/commands`, { data: { command: vent, value: 150, request_id: 'older', confirmed: true } });
  const control = page.getByTestId(`command-${vent}`);
  await expect(control.getByTestId('command-state')).toHaveAttribute('data-state', 'REJECTED');
  await loseAnswers(page, false);
  await askForVent(page, '40');
  await control.getByTestId('confirm-button').click();
  await expect(control.getByTestId('command-error')).toContainText('Cancel does not recall it');
  await expect(control.getByTestId('command-state')).toHaveCount(0);
  await control.getByTestId('cancel-button').click();
  await expect(control.getByTestId('command-error')).toHaveCount(0);
  await askForVent(page, '10');
  const warning = page.getByTestId('unsettled');
  await expect(warning).toContainText('40');
  await expect(warning).toContainText('outcome unknown');
  await page.getByTestId('nav-overview').click();
  await expect(warning).toBeVisible();
  await warning.getByTestId('unsettled-dismiss').click();
  await expect(warning).toHaveCount(0);
});

test('REQ-VIS-046: once the journal knows a command whose answer was lost, its result is the only one shown', async ({ page }) => {
  await start(quiet);
  await loseAnswers(page, true);
  await open(page, 'commands');
  const control = await askForVent(page, '40');
  await control.getByTestId('confirm-button').click();
  await expect(control.getByTestId('command-state')).toContainText('40 %', { timeout: 10_000 });
  await expect(control.getByTestId('command-error')).toHaveCount(0);
  await expect(control.getByTestId('confirm-step')).toHaveCount(0);
  await expect(page.getByTestId('unsettled')).toHaveCount(0);
});

test('REQ-VIS-046: while blind no alarm can be acknowledged and the buttons look it at once; one cut off by the loss is not called failed', async ({ page }) => {
  await start(tankLow);
  await open(page, 'alarms');
  const buttons = [page.getByTestId(`ack-${tankAlarm}`), page.getByTestId('ack-all')];
  await expect(buttons[0]).toBeVisible({ timeout: 20_000 });
  const ink = (button: Locator) =>
    button.evaluate((e) => {
      const probe = document.createElement('span');
      probe.style.color = 'var(--text-disabled)';
      e.parentElement?.append(probe);
      const disabled = getComputedStyle(probe).color;
      probe.remove();
      return { shown: getComputedStyle(e).color, disabled };
    });
  for (const button of buttons) {
    const now = await ink(button);
    expect(now.shown).not.toBe(now.disabled);
  }
  site.signal('SIGSTOP');
  await buttons[0].click();
  await expect(page.getByTestId('blind')).toBeVisible({ timeout: NOTICED_WITHIN_MS });
  for (const button of buttons) {
    const now = await ink(button);
    expect(now.shown).toBe(now.disabled);
    await expect(button).toBeDisabled();
  }
  await expect(page.locator('main')).toContainText('it is not known whether the server recorded it');
  await expect(page.locator('main')).not.toContainText('Could not');
  await shot(page, 'alarms-blind');
});

test('REQ-VIS-045: a first snapshot that takes longer than the silence limit is waited for, not fetched again and again', async ({ page }) => {
  await start(quiet);
  let connections = 0;
  await page.routeWebSocket('**/api/v1/ws', (ws) => {
    connections++;
    const server = ws.connectToServer();
    let snapshotAt = 0;
    server.onMessage((data) => {
      const { type } = JSON.parse(String(data)) as { type: string };
      if (type === 'snapshot') snapshotAt = Date.now() + 9_000;
      if (type === 'hello') ws.send(data);
      else setTimeout(() => ws.send(data), Math.max(0, snapshotAt - Date.now()));
    });
  });
  await page.goto(`${site.base}/#/overview`);
  await expect(page.getByTestId('connection')).toContainText('loading the current state', { timeout: 20_000 });
  await expect(page.getByTestId('alarm-banner')).toContainText('Alarms not known');
  await expect(page.getByTestId('connection')).toContainText('live', { timeout: 20_000 });
  expect(connections).toBe(1);
});

test('REQ-VIS-045: after a return no trend line crosses the time without data, even before the history is read', async ({ page }) => {
  await start(quiet);
  await open(page, 'area/site/all');
  const line = page.getByTestId(`sparkline-${tank}`).locator('path');
  await expect(line).toBeAttached({ timeout: 20_000 });
  await page.route('**/api/v1/history?*', () => {});
  site.signal('SIGKILL');
  await expect(page.getByTestId('blind')).toBeVisible({ timeout: CLOSED_WITHIN_MS });
  await page.waitForTimeout(3_000);
  site = await site.restart(set(tankLow));
  await expect(page.getByTestId('blind')).toHaveCount(0, { timeout: BACK_WITHIN_MS });
  await expect(page.getByTestId(`value-${tank}`)).toHaveText('12', { timeout: 20_000 });
  const [beforeTheLoss, ...sinceTheReturn] = (await line.getAttribute('d'))!.split('M').filter((segment) => segment !== '');
  const rightEdge = 198;
  const outage = 0.9;
  const lineEnds = Number(beforeTheLoss.match(/H([\d.]+)\s*$/)![1]);
  const lineResumes = Math.min(rightEdge, ...sinceTheReturn.map((segment) => Number.parseFloat(segment)));
  expect(lineResumes - lineEnds).toBeGreaterThanOrEqual(outage);
});

async function answerPosts(page: Page, answers: ((route: Route) => Promise<void>)[], url = '**/api/v1/commands'): Promise<void> {
  await page.route(url, async (route) => {
    if (route.request().method() !== 'POST') return route.continue();
    return (answers.shift() ?? ((r: Route) => r.continue()))(route);
  });
}

const cutOff = (route: Route) => route.abort();
const late = (route: Route) => route.continue({ postData: { ...route.request().postDataJSON(), mark: '0.0.0' } });
const refusedWith = (status: number, code: string, message = 'injected') => (route: Route) => route.fulfill({ status, json: { error: { code, message } } });

test('REQ-VIS-046: a retry refused as late ends the unknown, and one the server could not take does not', async ({ page }) => {
  await start(quiet);
  await answerPosts(page, [cutOff, refusedWith(503, 'stopped', 'the Command Service has stopped'), late, refusedWith(409, 'superseded', 'Nothing was sent: look at the value and confirm again.')]);
  await open(page, 'commands');
  const control = await askForVent(page, '40');
  const error = control.getByTestId('command-error');
  const warning = page.getByTestId('unsettled');
  await control.getByTestId('confirm-button').click();
  await expect(error).toContainText('may still be carried out');
  await control.getByTestId('confirm-button').click();
  await expect(error).toContainText('The Command Service has stopped.');
  await expect(error).toContainText('still unknown');
  await expect(warning).toContainText('outcome unknown');
  await control.getByTestId('confirm-button').click();
  await expect(error).toContainText('Nothing was sent');
  await expect(warning).toHaveCount(0);
  await expect(page.locator('body')).not.toContainText('may still be carried out');
  await control.getByTestId('confirm-button').click();
  await expect(error).toContainText('look at the value and confirm again');
  await control.getByTestId('confirm-button').click();
  await expect(control.getByTestId('command-state')).toContainText('40 %', { timeout: 10_000 });
});

test('REQ-VIS-047: a command refused as late twice in a row says the connection is too slow and names the stop at the equipment', async ({ page }) => {
  await start(quiet);
  await answerPosts(page, [late, late]);
  await open(page, 'commands');
  const control = await askForVent(page, '40');
  await control.getByTestId('confirm-button').click();
  await expect(control.getByTestId('command-error')).toContainText('confirm again');
  await control.getByTestId('confirm-button').click();
  await expect(control.getByTestId('command-error')).toContainText('too slow');
  await expect(control.getByTestId('command-error')).toContainText('stop at the equipment');
});

test('REQ-VIS-046: another button opens its own dialog while a command waits for an unknown answer', async ({ page }) => {
  await start(quiet);
  await answerPosts(page, [cutOff]);
  await open(page, 'mimics');
  const start40 = page.locator('#vent-open');
  await expect(start40).toHaveClass(/iron-command(\s|$)/, { timeout: 20_000 });
  await start40.click();
  await page.getByTestId('mimic-confirm-button').click();
  await expect(page.getByTestId('mimic-command-error')).toContainText('outcome is unknown');
  await page.locator('#vent-close').click();
  await expect(page.getByTestId('mimic-confirm')).toContainText('0 %');
  await expect(page.getByTestId('mimic-command-error')).toHaveCount(0);
  await expect(page.getByTestId('unsettled')).toContainText('outcome unknown');
  await shot(page, 'unsettled-strip');
  await page.getByTestId('mimic-confirm-button').click();
  await expect(page.getByTestId('mimic-command-state')).toContainText('0 %', { timeout: 10_000 });
});

const mainsSwitch = 'site.irrigation';

async function startWithSwitch(): Promise<void> {
  const project = copyExample('greenhouse');
  const commands = ['site:', '  irrigation:', '    target: modbus://gh_node_1/holding/0x0020', '    type: bool', '    protection: "Dry-run relay"', ''];
  writeFileSync(join(project, 'config/commands/irrigation.yaml'), commands.join('\n'));
  mkdirSync(join(project, 'config/mimics'), { recursive: true });
  const button = (id: string, value: boolean, y: number) =>
    `<g id="${id}" data-iron-command="${mainsSwitch}" data-iron-command-value="${value}"><rect x="10" y="${y}" width="90" height="36"/></g>`;
  writeFileSync(
    join(project, 'config/mimics/overview.svg'),
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 200">${button('on', true, 10)}${button('off', false, 60)}</svg>`,
  );
  site = await runDev(project, set(quiet));
}

function hanging(): { route: (route: Route) => Promise<void>; arrive: () => void } {
  let arrive = () => {};
  const arrived = new Promise<void>((r) => (arrive = r));
  return {
    arrive,
    route: async (route) => {
      await arrived;
      const answer = await route.fetch();
      await route.fulfill({ response: answer });
    },
  };
}

async function issued(command: string): Promise<(number | boolean)[]> {
  const { commands } = (await (await fetch(`${site.base}/api/v1/commands`)).json()) as { commands: { command: string; value: number | boolean }[] };
  return commands.filter((c) => c.command === command).map((c) => c.value);
}

test('REQ-VIS-046: a Stop on a mimic is sent while its own Start hangs, and the Start that arrives later is refused', async ({ page }) => {
  await startWithSwitch();
  const start = hanging();
  await answerPosts(page, [start.route]);
  await open(page, 'mimics');
  await expect(page.locator('#on')).toHaveClass(/iron-command(\s|$)/, { timeout: 20_000 });
  await page.locator('#on').click();
  await page.getByTestId('mimic-confirm-button').click();
  await expect(page.locator('#on')).toHaveClass(/iron-command-refused/);
  await page.locator('#off').click();
  await page.getByTestId('mimic-confirm-button').click();
  await expect(page.getByTestId('mimic-command-state')).toContainText('Off');
  start.arrive();
  await expect(page.getByTestId('mimic-command-error')).toContainText('The earlier On: Nothing was sent: this command was changed');
  await expect(page.getByTestId('mimic-command-error')).toContainText('stop at the equipment');
  expect(await issued(mainsSwitch)).toEqual([false]);
});

test('REQ-VIS-046: on the commands screen a hanging command blocks neither its Off nor another command, and its refusal stays', async ({ page }) => {
  await startWithSwitch();
  const start = hanging();
  await answerPosts(page, [start.route]);
  await open(page, 'commands');
  const control = page.getByTestId(`command-${mainsSwitch}`);
  await control.getByTestId('setpoint-input').selectOption('true');
  await control.getByTestId('send-button').click();
  await control.getByTestId('confirm-button').click();
  await control.getByTestId('setpoint-input').selectOption('false');
  await control.getByTestId('send-button').click();
  await control.getByTestId('confirm-button').click();
  await expect(control.getByTestId('command-state')).toContainText('Off');
  start.arrive();
  await expect(control.getByTestId('command-error')).toContainText('The earlier On');
  const other = await askForVent(page, '40');
  await expect(control.getByTestId('command-error')).toContainText('The earlier On');
  await other.getByTestId('confirm-button').click();
  await expect(other.getByTestId('command-state')).toContainText('40 %', { timeout: 10_000 });
  await expect(control.getByTestId('command-error')).toContainText('The earlier On');
  expect(await issued(mainsSwitch)).toEqual([false]);
});

test('REQ-VIS-046: an unknown command is still named with its time after a reload, and the journal is asked for it by its request_id', async ({ page }) => {
  await start(quiet);
  let requestId = '';
  await answerPosts(page, [
    (route) => {
      requestId = route.request().postDataJSON().request_id;
      return route.abort();
    },
  ]);
  await open(page, 'commands');
  const control = await askForVent(page, '40');
  await control.getByTestId('confirm-button').click();
  const warning = page.getByTestId('unsettled');
  await expect(warning).toContainText(/sent by local at \d\d:\d\d:\d\d/);
  await page.reload();
  await expect(warning).toContainText(/40.*sent by local at \d\d:\d\d:\d\d, outcome unknown/);
  const headers = { 'Content-Type': 'application/json' };
  await fetch(`${site.base}/api/v1/commands`, { method: 'POST', headers, body: command(40, requestId, await markHeard()) });
  await expect(warning).toContainText('succeeded', { timeout: 40_000 });
});

test('REQ-VIS-047: a refused switch to manual stays explained in plain words', async ({ page }) => {
  await start(quiet);
  await answerPosts(page, [late], '**/api/v1/manual');
  await open(page, 'commands');
  await page.getByTestId(`command-${vent}`).getByTestId('manual-button').click();
  const refused = page.getByTestId('manual-error');
  await expect(refused).toContainText('Not switched: the request reached the server too late');
  await page.waitForTimeout(4_000);
  await expect(refused).toBeVisible();
  await expect(page.getByTestId('manual-scope')).toHaveCount(0);
  await page.getByTestId(`command-${vent}`).getByTestId('manual-button').click();
  await expect(page.getByTestId('manual-scope')).toHaveCount(1);
  await expect(refused).toHaveCount(0);
});

async function markHeard(): Promise<string> {
  const socket = new WebSocket(`${site.base.replace('http', 'ws')}/api/v1/ws`);
  const hello = await new Promise<string>((heard) => (socket.onmessage = (event) => heard(String(event.data))));
  socket.close();
  return (JSON.parse(hello) as { mark: string }).mark;
}

function command(value: number, requestId: string, mark: string): string {
  return JSON.stringify({ command: vent, value, request_id: requestId, confirmed: true, mark });
}

function abandoned(body: string): Promise<string> {
  const { port, host } = new URL(site.base);
  return new Promise((answered) => {
    let answer = '';
    const socket = connect(Number(port), '127.0.0.1');
    socket.on('data', (bytes) => (answer += String(bytes)));
    socket.on('close', () => answered(answer));
    socket.write(`POST /api/v1/commands HTTP/1.1\r\nHost: ${host}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: ${body.length}\r\n\r\n${body}`);
  });
}

test('REQ-CMD-034: a command left in the socket of a frozen server is not carried out when the server runs again', async () => {
  await start(quiet);
  const mark = await markHeard();
  site.signal('SIGSTOP');
  const answer = abandoned(command(40, 'old-start', mark));
  await new Promise((r) => setTimeout(r, 11_000));
  site.signal('SIGCONT');
  expect(await answer).toContain('"late"');
  const headers = { 'Content-Type': 'application/json' };
  const stop = await fetch(`${site.base}/api/v1/commands`, { method: 'POST', headers, body: command(0, 'new-stop', await markHeard()) });
  expect(stop.status).toBe(202);
  const { commands } = (await (await fetch(`${site.base}/api/v1/commands`)).json()) as { commands: { request_id: string }[] };
  const ids = commands.map((c) => c.request_id);
  expect(ids).toContain('new-stop');
  expect(ids).not.toContain('old-start');
});

test('REQ-API-033: a command refused as late says nothing was sent, and Confirm sends it with the same request_id', async ({ page }) => {
  await start(quiet);
  const sent: { request_id: string; mark: string }[] = [];
  await page.route('**/api/v1/commands', async (route) => {
    if (route.request().method() !== 'POST') return route.continue();
    const body = route.request().postDataJSON();
    sent.push(body);
    return route.continue(sent.length === 1 ? { postData: { ...body, mark: '0.0.0' } } : {});
  });
  await open(page, 'commands');
  const control = await askForVent(page, '40');
  await control.getByTestId('confirm-button').click();
  await expect(control.getByTestId('command-error')).toContainText('Nothing was sent');
  await expect(page.getByTestId('unsettled')).toHaveCount(0);
  await control.getByTestId('confirm-button').click();
  await expect(control.getByTestId('command-state')).toContainText('40 %', { timeout: 10_000 });
  expect(sent).toHaveLength(2);
  expect(sent[1].request_id).toBe(sent[0].request_id);
  expect(sent[1].mark).not.toBe('');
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
