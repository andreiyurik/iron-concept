import { expect, type Locator, type Page, test } from '@playwright/test';
import type { Dashboard, Widget } from '../src/lib/types';
import { copyExample, type DevSite, runDev } from './devsite';

const SITE_SCREEN = 'config/dashboards/pump_station.yaml';
let site: DevSite;

test.beforeAll(async () => {
  site = await runDev(copyExample('pump_station'));
});

test.afterAll(async () => {
  await site.stop();
});

async function open(page: Page, hash: string): Promise<void> {
  await page.goto(`${site.base}/#/${hash}`);
  await expect(page.getByTestId('connection')).toContainText('live', { timeout: 20_000 });
}

async function tops(page: Page): Promise<number[]> {
  const boxes = await page.locator('main .grid').first().locator(':scope > .cell').all();
  return Promise.all(boxes.map(async (cell) => Math.round((await cell.boundingBox())?.y ?? -1)));
}

test('REQ-VIS-033 REQ-VIS-036: a dashboard is reached from the navigation, shows live values, and reflows by its own width', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await open(page, 'overview');
  await page.getByTestId('nav-dashboard-pump_station').click();
  await expect(page.getByTestId('dashboard-pump_station')).toBeVisible();
  await expect(page.getByTestId('value-station.tank_level')).toHaveText(/^\d/, { timeout: 20_000 });
  await expect(page.getByTestId('value-pump_1.running')).toHaveText('Stopped');
  await expect(page.getByTestId('trend-chart')).toBeVisible();
  await expect(page.getByTestId('widget-mimic').getByTestId('mimic').locator('svg')).toBeVisible();

  const wide = await tops(page);
  expect(new Set(wide.slice(0, 3)).size, 'three thirds share a row').toBe(1);
  expect(wide[3], 'two halves share a row').toBe(wide[4]);
  await page.setViewportSize({ width: 820, height: 1180 });
  const tablet = await tops(page);
  expect(tablet[0]).toBe(tablet[1]);
  expect(tablet[3], 'a half takes the whole row of a tablet').toBeLessThan(tablet[4]);
  for (const width of [1280, 820, 390]) {
    await page.setViewportSize({ width, height: 900 });
    const overflow = () => page.locator('main').evaluate((main) => main.scrollWidth - main.clientWidth);
    await expect.poll(overflow, `no sideways scrolling at ${width} px`).toBeLessThanOrEqual(0);
  }
});

test('REQ-VIS-037 REQ-TYP-025: an instance shows its type\'s screen, and every tag stays one click away', async ({ page }) => {
  await open(page, 'area/pump_1');
  const screen = page.getByTestId('dashboard-pump_1');
  await expect(screen.getByRole('heading', { name: 'Pump 1', level: 2 })).toBeVisible();
  await expect(screen.getByTestId('widget-command_button')).toHaveCount(1);
  await screen.getByTestId('all-tags').click();
  await expect(page.getByTestId('area-pump_1').locator('article')).toHaveCount(3);
  await expect(page.getByTestId('area-pump_1').getByRole('button', { name: /start/i })).toHaveCount(0);
  await page.getByTestId('area-dashboard').click();
  await expect(screen).toBeVisible();
  await open(page, 'area/station');
  await expect(page.getByTestId('area-station')).toBeVisible();
});

test('REQ-VIS-056: a question before a command says simulator in a simulation, and device on a site or when the server does not say', async ({ page }) => {
  let told: Record<string, unknown> = { simulation: true };
  await page.route('**/api/v1/tags', async (route) => {
    const response = await route.fetch();
    const { simulation: _, ...answer } = (await response.json()) as Record<string, unknown>;
    await route.fulfill({ response, json: { ...answer, ...told } });
  });
  for (const [answer, sentence] of [
    [{ simulation: true }, 'This writes to the simulator.'],
    [{ simulation: false }, 'This writes to the device.'],
    [{}, 'This writes to the device.'],
  ] as const) {
    told = answer;
    await open(page, 'dashboard/pump_station');
    await page.reload();
    await page.getByTestId('widget-faceplate').getByTestId('button-pump_1.run').getByTestId('ask-true').click();
    await expect(page.getByRole('alertdialog')).toContainText(sentence);
    await open(page, 'commands');
    const control = page.getByTestId('command-pump_1.run');
    await control.getByTestId('setpoint-input').selectOption('true');
    await control.getByTestId('send-button').click();
    await expect(control.getByTestId('confirm-step')).toContainText(sentence);
  }
});

test('REQ-VIS-038 REQ-VIS-039: a button on a faceplate asks, sends nothing until confirmed, and shows the outcome', async ({ page }) => {
  const sent: string[] = [];
  page.on('request', (request) => {
    if (request.method() === 'POST' && request.url().endsWith('/api/v1/commands')) sent.push(request.postData() ?? '');
  });
  await open(page, 'dashboard/pump_station');
  const start = page.getByTestId('widget-faceplate').getByTestId('button-pump_1.run');
  await start.getByTestId('ask-true').click();
  await expect(start.getByRole('alertdialog')).toContainText(/: Start, writes On\. This writes to the simulator/);
  await start.getByRole('button', { name: 'Cancel' }).click();
  await expect(start.getByRole('alertdialog')).toHaveCount(0);
  expect(sent).toEqual([]);

  await start.getByTestId('ask-true').click();
  await start.getByRole('button', { name: 'Confirm' }).click();
  await expect(start.getByTestId('mimic-command-state')).toHaveAttribute('data-state', 'CONFIRMED', { timeout: 20_000 });
  expect(sent.map((body) => JSON.parse(body))).toMatchObject([{ command: 'pump_1.run', value: true, confirmed: true }]);
  await expect(page.getByTestId('value-pump_1.running')).toHaveText('Running');
  await expect(start.getByTestId('now')).toHaveText('Running');
  await expect(start.getByTestId('ask-false')).toHaveText('Stop…');
});

test('REQ-VIS-039: a role that may not send the command sees why, and the button is off', async ({ page }) => {
  await page.route('**/api/v1/commands', async (route) => {
    const answer = await route.fetch();
    const body = await answer.json();
    for (const def of body.definitions) def.allowed = false;
    await route.fulfill({ response: answer, json: body });
  });
  await open(page, 'area/pump_1');
  const start = page.getByTestId('button-pump_1.run');
  await expect(start).toContainText('This command needs the operator role.');
  await expect(start.getByTestId('ask-true')).toBeDisabled();

  await page.goto(`${site.base}/#/dashboard/pump_station`);
  const drawing = page.getByTestId('widget-mimic');
  await expect(drawing.getByTestId('mimic-refusal')).toHaveText('Buttons are off: This command needs the operator role.');
  await expect(drawing.locator('[data-iron-command]').first()).toHaveAttribute('aria-disabled', 'true');
  await drawing.locator('[data-iron-command]').first().dispatchEvent('click');
  await expect(page.getByRole('alertdialog')).toHaveCount(0);
});

test('REQ-VIS-040: a saved dashboard shows without a reload, and closes a question that was open', async ({ page }) => {
  await open(page, 'dashboard/pump_station');
  const original = site.read(SITE_SCREEN);
  const start = page.getByTestId('button-pump_1.run');
  await start.getByTestId('ask-true').click();
  await expect(start.getByRole('alertdialog')).toBeVisible();
  try {
    site.write(SITE_SCREEN, 'title: Edited live\nwidgets:\n  - { type: text, text: "Call the shift lead" }\n  - { type: setpoint, command: pump_1.run }\n');
    await expect(page.getByRole('heading', { name: 'Edited live' })).toBeVisible({ timeout: 15_000 });
    await expect(page.getByTestId('nav-dashboard-pump_station')).toHaveText('Edited live');
    await expect(page.getByText('Call the shift lead')).toBeVisible();
    await expect(page.getByRole('alertdialog')).toHaveCount(0);
    await expect(page.getByTestId('widget-setpoint').getByTestId('setpoint-input')).toBeVisible();

    site.write(SITE_SCREEN, 'widgets:\n  - { type: numeric, tag: station.tank_levl }\n');
    await expect(page.getByText('IRON-E161')).toBeVisible({ timeout: 15_000 });
    await expect(page.getByText('Call the shift lead')).toBeVisible();
  } finally {
    site.write(SITE_SCREEN, original);
  }
  await expect(page.getByTestId('value-station.tank_level')).toBeVisible({ timeout: 15_000 });
});

const START: Widget = { type: 'command_button', command: 'pump_1.run', buttons: [{ value: true, label: 'Start' }], title: null, width: 'quarter' };

async function serve(page: Page, dashboards: Dashboard[]): Promise<void> {
  await page.route('**/api/v1/dashboards', (route) => route.fulfill({ json: { dashboards } }));
}

test('REQ-VIS-039: an open question closes with its screen, though the next one has the same button in the same place', async ({ page }) => {
  await serve(page, ['left', 'right'].map((name) => ({ name, title: name, widgets: [START] })));
  await open(page, 'dashboard/left');
  await page.getByTestId('ask-true').click();
  await expect(page.getByRole('alertdialog')).toBeVisible();
  await page.getByTestId('nav-dashboard-right').click();
  await expect(page.getByTestId('dashboard-right')).toBeVisible();
  await expect(page.getByRole('alertdialog')).toHaveCount(0);
  await expect(page.getByTestId('ask-true')).toBeEnabled();
});

test('REQ-VIS-039: a button goes off, saying why, when the list of commands can no longer be read', async ({ page }) => {
  await open(page, 'area/pump_1');
  await expect(page.getByTestId('ask-true')).toBeEnabled();
  await page.route('**/api/v1/commands', (route) => route.fulfill({ status: 503, body: '{}' }));
  await expect(page.getByTestId('ask-true')).toBeDisabled({ timeout: 10_000 });
  await expect(page.getByTestId('button-pump_1.run')).toContainText('Cannot read the command journal');
  await page.unroute('**/api/v1/commands');
  await expect(page.getByTestId('ask-true')).toBeEnabled({ timeout: 10_000 });
});

test('REQ-VIS-044: a control speaks the operator\'s words, and a widget whose tag is missing names it', async ({ page }) => {
  await page.route('**/api/v1/commands', async (route) => {
    const answer = await route.fetch();
    const body = await answer.json();
    const def = body.definitions.find((d: { command: string }) => d.command === 'pump_1.run');
    def.rules = [{ rule: 'pump_1.run.tank_high', when: 'station.tank_level > 80', until: null, at: null, from: null, to: null, days: null, on_delay_ms: 0, off_delay_ms: 0, value: true, release: null, manual: false }];
    body.manual = [{ scope: 'pump_1', identity: 'ann', role: 'operator', reason: null, ts: 0 }];
    await route.fulfill({ response: answer, json: body });
  });
  await serve(page, [
    {
      name: 'words',
      title: null,
      widgets: [
        { type: 'setpoint', command: 'pump_1.run', title: 'North pump', width: 'half' },
        { type: 'status', tag: 'pump_1.running', when_true: 'Turning', when_false: 'At rest', title: null, width: 'quarter' },
        { type: 'numeric', tag: 'station.gone', title: null, width: 'quarter' },
      ],
    },
  ]);
  await open(page, 'dashboard/words');
  const control = page.getByTestId('widget-setpoint');
  await expect(control.getByTestId('feedback-value')).toHaveText(/^(Turning|At rest)$/, { timeout: 20_000 });
  await expect(control).toContainText('Tank high');
  await expect(control).toContainText('Pump 1 — rules here send nothing');
  await control.getByTestId('setpoint-input').selectOption('true');
  await control.getByTestId('send-button').click();
  await expect(control.getByTestId('confirm-step')).toContainText('Set North pump from');
  const text = (await control.textContent()) ?? '';
  expect(text).not.toMatch(/[a-z0-9]+_[a-z0-9_]+|\w+\.\w+_|WRITE path/);
  await expect(control.getByRole('link', { name: 'Commands' })).toHaveAttribute('href', '#/commands');
  await expect(page.getByTestId('missing-tag')).toContainText('station.gone');
});

test('REQ-VIS-043: the card and the mimic show one number for one tag', async ({ page }) => {
  await open(page, 'dashboard/pump_station');
  await expect(page.getByTestId('value-station.tank_level')).toHaveText(/^\d+\.\d$/, { timeout: 20_000 });
  await expect
    .poll(() =>
      page.evaluate(() => {
        const card = document.querySelector('[data-testid="value-station.tank_level"]')?.textContent;
        const drawn = document.querySelector('[data-testid="mimic"] text[data-iron-tag="station.tank_level"]')?.textContent;
        return drawn === `${card} %`;
      }),
    )
    .toBe(true);
});

test('the legend of a trend keeps its heading over its numbers, and the tag beside its name in one size', async ({ page }) => {
  await open(page, 'trends/station.tank_level,station.flow');
  const legend = page.getByTestId('trend-legend');
  await expect(legend.getByTestId('pen-value-station.flow')).toHaveText(/\d/, { timeout: 20_000 });
  const right = (cell: Locator) =>
    cell.evaluate((e) => {
      const text = document.createRange();
      text.selectNodeContents(e);
      return text.getBoundingClientRect().right;
    });
  const heading = await right(legend.getByRole('columnheader', { name: 'Latest' }));
  for (const cell of await legend.locator('td.num').all()) expect(Math.abs((await right(cell)) - heading)).toBeLessThan(1);
  const row = legend.getByTestId('pen-station.flow');
  const size = (e: Element) => getComputedStyle(e).fontSize;
  expect(await row.getByText('station.flow').evaluate(size)).toBe(await row.getByText('Flow', { exact: true }).evaluate(size));
});

test('REQ-VIS-040: a reload of the dashboards that fails is retried, and its message goes', async ({ page }) => {
  await open(page, 'dashboard/pump_station');
  const original = site.read(SITE_SCREEN);
  let failures = 1;
  await page.route('**/api/v1/dashboards', (route) => (failures-- > 0 ? route.fulfill({ status: 503, body: '{}' }) : route.continue()));
  try {
    site.write(SITE_SCREEN, original.replace('title: Pump station', 'title: Second try'));
    await expect(page.getByText('Cannot read the dashboards')).toBeVisible({ timeout: 15_000 });
    await expect(page.getByRole('heading', { name: 'Second try' })).toBeVisible({ timeout: 10_000 });
    await expect(page.getByText('Cannot read the dashboards')).toHaveCount(0);
  } finally {
    site.write(SITE_SCREEN, original);
  }
});

test('REQ-VIS-039: the question names the button and the value it writes, whatever the label says', async ({ page }) => {
  await page.route('**/api/v1/commands', async (route) => {
    const answer = await route.fetch();
    const body = await answer.json();
    Object.assign(body.definitions.find((d: { command: string }) => d.command === 'pump_1.run'), { type: 'float32', unit: '%' });
    await route.fulfill({ response: answer, json: body });
  });
  const buttons = [{ value: 100, label: 'Stop' }, { value: 0, label: 'Close' }];
  await serve(page, [{ name: 'labels', title: null, widgets: [{ ...START, buttons, title: 'Valve' } as Widget] }]);
  await open(page, 'dashboard/labels');
  await page.getByTestId('ask-100').click();
  await expect(page.getByRole('alertdialog')).toContainText('Valve: Stop, writes 100 %.');
});
