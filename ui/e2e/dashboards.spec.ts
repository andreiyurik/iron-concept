import { expect, type Page, test } from '@playwright/test';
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
  await expect(screen.getByTestId('widget-command_button')).toHaveCount(2);
  await screen.getByTestId('all-tags').click();
  await expect(page.getByTestId('area-pump_1').locator('article')).toHaveCount(3);
  await expect(page.getByTestId('area-pump_1').getByRole('button', { name: /start/i })).toHaveCount(0);
  await page.getByTestId('area-dashboard').click();
  await expect(screen).toBeVisible();
  await open(page, 'area/station');
  await expect(page.getByTestId('area-station')).toBeVisible();
});

test('REQ-VIS-038 REQ-VIS-039: a button on a faceplate asks, sends nothing until confirmed, and shows the outcome', async ({ page }) => {
  const sent: string[] = [];
  page.on('request', (request) => {
    if (request.method() === 'POST' && request.url().endsWith('/api/v1/commands')) sent.push(request.postData() ?? '');
  });
  await open(page, 'dashboard/pump_station');
  const start = page.getByTestId('widget-faceplate').getByTestId('button-pump_1.run=true');
  await start.getByTestId('ask').click();
  await expect(start.getByRole('alertdialog')).toContainText('pump_1.run = true');
  await start.getByRole('button', { name: 'Cancel' }).click();
  await expect(start.getByRole('alertdialog')).toHaveCount(0);
  expect(sent).toEqual([]);

  await start.getByTestId('ask').click();
  await start.getByRole('button', { name: 'Confirm' }).click();
  await expect(start.getByTestId('mimic-command-state')).toHaveAttribute('data-state', 'CONFIRMED', { timeout: 20_000 });
  expect(sent.map((body) => JSON.parse(body))).toMatchObject([{ command: 'pump_1.run', value: true, confirmed: true }]);
  await expect(page.getByTestId('value-pump_1.running')).toHaveText('Running');
});

test('REQ-VIS-039: a role that may not send the command sees why, and the button is off', async ({ page }) => {
  await page.route('**/api/v1/commands', async (route) => {
    const answer = await route.fetch();
    const body = await answer.json();
    for (const def of body.definitions) def.allowed = false;
    await route.fulfill({ response: answer, json: body });
  });
  await open(page, 'area/pump_1');
  const start = page.getByTestId('button-pump_1.run=true');
  await expect(start).toContainText('This command needs the operator role.');
  await expect(start.getByTestId('ask')).toBeDisabled();
});

test('REQ-VIS-040: a saved dashboard shows without a reload, and closes a question that was open', async ({ page }) => {
  await open(page, 'dashboard/pump_station');
  const original = site.read(SITE_SCREEN);
  const start = page.getByTestId('button-pump_1.run=true');
  await start.getByTestId('ask').click();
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
