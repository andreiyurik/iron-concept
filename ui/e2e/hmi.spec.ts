import { expect, test } from '@playwright/test';
import type { AlarmView, ServerMessage } from '../src/lib/types';
import { alarmOf, injectMessages } from './inject';

const vent = 'site.vent_setpoint';
const feedback = 'site.vent_position';
const alarmTag = 'site.outdoor_temperature';
const otherTag = 'zone_1.humidity';
const areas = ['site', 'zone_1', 'zone_2'];
const screens = ['overview', ...areas.map((a) => `area-${a}`), 'trends', 'alarms', 'commands'];
const pens = ['zone_1.air_temperature', 'zone_1.humidity'];

function onlyAlarms(alarms: AlarmView[]): (message: ServerMessage) => ServerMessage | null {
  return (message) => {
    if (message.type === 'snapshot') return { ...message, alarms };
    return message.type === 'alarm' ? null : message;
  };
}

test('REQ-VIS-015, REQ-VIS-021: the top bar and the alarm banner stay on every screen, and navigation reaches each', async ({ page }) => {
  await page.goto('/');
  await expect(page.getByTestId('connection')).toHaveText('live', { timeout: 20_000 });
  for (const screen of screens) {
    await page.getByTestId(`nav-${screen}`).click();
    for (const always of ['site', 'clock', 'clock-trust', 'connection', 'session', 'alarm-banner']) {
      await expect(page.getByTestId(always), `${always} on ${screen}`).toBeVisible();
    }
    await expect(page.locator('main')).toHaveAttribute('data-testid', `screen-${screen.split('-')[0]}`);
  }
  await expect(page.getByTestId('site')).not.toBeEmpty();
  await expect(page.getByTestId('clock-trust')).toHaveText('samples trusted');
});

test('REQ-VIS-015: the banner counts alarms by priority, shows the most urgent, and jumps to the alarm summary', async ({ page }) => {
  await injectMessages(page, onlyAlarms([alarmOf(alarmTag, 'injected_p3', 3, true), alarmOf(alarmTag, 'injected_p1', 1, true)]));
  await page.goto('/#/area/zone_1');
  const banner = page.getByTestId('alarm-banner');
  await expect(banner.getByTestId('alarm-counts')).toContainText('P1');
  await expect(banner.getByTestId('alarm-counts')).toContainText('P3');
  await expect(banner.getByTestId('alarm-banner-newest')).toContainText('P1');
  await expect(banner.getByTestId('alarm-banner-newest')).toContainText('Active, unacknowledged');
  await banner.getByTestId('alarm-banner-jump').click();
  await expect(page.getByTestId('alarm-list')).toBeVisible();
});

test('REQ-VIS-048: what to do, the cause and the consequence stand beside the button that acknowledges the alarm', async ({ page }) => {
  const told = { operator_action: 'Open the inlet by hand.', cause: 'The well pump has stopped.', consequence: 'Irrigation runs dry.' };
  await injectMessages(page, onlyAlarms([{ ...alarmOf(alarmTag, 'told', 1, true), ...told }, alarmOf(alarmTag, 'untold', 2, true)]));
  await page.goto('/#/alarms');
  const row = page.getByTestId(`alarm-${alarmTag}/told`);
  await expect(row.getByRole('button', { name: /^Acknowledge/ })).toBeVisible();
  for (const text of Object.values(told)) await expect(row.getByText(text)).toBeVisible();
  await expect(page.getByTestId(`guidance-${alarmTag}/untold`)).toHaveCount(0);
  await page.setViewportSize({ width: 768, height: 1024 });
  await expect(row.getByRole('button', { name: /^Acknowledge/ })).toBeInViewport({ ratio: 1 });
  await expect(page.getByTestId(`guidance-${alarmTag}/told`)).toBeInViewport({ ratio: 1 });
});

test('REQ-VIS-053: an UNCERTAIN value of a simulated tag says it is simulated, another does not', async ({ page }) => {
  await page.route('**/api/v1/tags', async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const tag of body.tags) tag.simulated = tag.path === alarmTag;
    await route.fulfill({ response, json: body });
  });
  await injectMessages(page, (message) => {
    if (message.type === 'snapshot') for (const state of Object.values(message.tags)) if (state) state.quality = 'UNCERTAIN';
    if (message.type === 'tag') message.state.quality = 'UNCERTAIN';
    return message;
  });
  await page.goto('/#/area/site/all');
  await expect(page.getByTestId(`quality-${alarmTag}`)).toHaveText('UNCERTAIN · SIMULATED', { timeout: 20_000 });
  await expect(page.getByTestId(`quality-${feedback}`)).toHaveText('UNCERTAIN');
  const card = (await page.getByTestId(`tag-${alarmTag}`).boundingBox())!;
  const badge = (await page.getByTestId(`quality-${alarmTag}`).boundingBox())!;
  expect(badge.x + badge.width).toBeLessThanOrEqual(card.x + card.width);
  await page.getByTestId(`tag-${alarmTag}`).getByRole('button').click();
  await expect(page.getByTestId('faceplate-quality')).toHaveText('UNCERTAIN · SIMULATED');
});

test('REQ-VIS-016: the alarm summary filters by priority and acknowledges only what is visible', async ({ page }) => {
  const acknowledged: string[] = [];
  await injectMessages(
    page,
    onlyAlarms([
      alarmOf(alarmTag, 'injected_p1', 1, true),
      alarmOf(alarmTag, 'injected_p2', 2, true),
      alarmOf(alarmTag, 'injected_p2_acknowledged', 2, false),
      alarmOf(otherTag, 'injected_p3', 3, true),
    ]),
  );
  await page.route('**/api/v1/alarms/**/acknowledge', async (route) => {
    const [, tag, alarm] = new URL(route.request().url()).pathname.match(/alarms\/([^/]+)\/([^/]+)\/acknowledge/) ?? [];
    acknowledged.push(`${tag}/${alarm}`);
    await route.fulfill({ json: { alarm: { ...alarmOf(tag, alarm, 2, false), message: 'acknowledged' } } });
  });
  await page.goto('/#/alarms');
  await expect(page.getByTestId(`alarm-${alarmTag}/injected_p1`)).toBeVisible();

  await page.getByTestId('filter-p2').click();
  await expect(page.getByTestId(`alarm-${alarmTag}/injected_p1`)).toHaveCount(0);
  await expect(page.getByTestId(`alarm-state-${alarmTag}/injected_p2`)).toHaveText('Active, unacknowledged');
  await expect(page.getByTestId(`alarm-state-${alarmTag}/injected_p2_acknowledged`)).toHaveText('Active, acknowledged');
  await expect(page.getByTestId('alarm-list')).not.toContainText('UNACK_ACTIVE');

  await page.getByTestId('ack-all').click();
  await expect(page.getByTestId(`alarm-state-${alarmTag}/injected_p2`)).toHaveText('Active, acknowledged');
  expect(acknowledged).toEqual(['site.outdoor_temperature/injected_p2']);
  await expect(page.getByTestId('ack-all')).toBeDisabled();

  await page.getByTestId('filter-p2').click();
  await expect(page.getByTestId(`alarm-${otherTag}/injected_p3`)).toBeVisible();
  await page.getByTestId('filter-area').selectOption('zone_1');
  await expect(page.getByTestId(`alarm-${alarmTag}/injected_p1`)).toHaveCount(0);
  await expect(page.getByTestId(`alarm-${otherTag}/injected_p3`)).toBeVisible();
  await page.getByTestId('filter-p1').click();
  await expect(page.getByTestId('alarm-list')).toContainText('No alarms match the filter.');
});

test('REQ-VIS-016: a failed acknowledgement is reported and the remaining alarms are still acknowledged', async ({ page }) => {
  await injectMessages(page, onlyAlarms([alarmOf(alarmTag, 'injected_p1', 1, true), alarmOf(otherTag, 'injected_p2', 2, true)]));
  await page.route('**/api/v1/alarms/**/acknowledge', async (route) => {
    const url = route.request().url();
    if (url.includes('injected_p1')) return route.fulfill({ status: 500, json: { error: { message: 'refused' } } });
    return route.fulfill({ json: { alarm: { ...alarmOf(otherTag, 'injected_p2', 2, false), message: 'acknowledged' } } });
  });
  await page.goto('/#/alarms');
  await page.getByTestId('ack-all').click();
  await expect(page.getByTestId(`alarm-state-${otherTag}/injected_p2`)).toHaveText('Active, acknowledged');
  await expect(page.getByTestId('ack-failed')).toContainText('1 alarm could not be acknowledged');
  await expect(page.getByTestId('ack-all')).toBeEnabled();
});

test('REQ-VIS-015: a returned alarm is dated as returned in the banner', async ({ page }) => {
  const returned = { ...alarmOf(alarmTag, 'injected_rtn', 2, true), state: 'UNACK_RTN' as const, active: false };
  await injectMessages(page, onlyAlarms([returned]));
  await page.goto('/#/overview');
  await expect(page.getByTestId('alarm-banner-newest')).toContainText('returned');
});

test('REQ-VIS-018: a trend of several pens reads the historian and a range change reads rollups', async ({ page }) => {
  await page.goto(`/#/trends/${encodeURIComponent(pens.join(','))}`);
  const chart = page.getByTestId('trend-chart');
  await expect(chart).toHaveAttribute('data-series', '2');
  await expect(chart).toHaveAttribute('data-points', /^([3-9]|\d{2,})$/, { timeout: 30_000 });
  await expect(chart.locator('canvas')).toBeVisible();
  for (const pen of pens) await expect(page.getByTestId(`pen-value-${pen}`)).not.toHaveText('—');

  const rollup = page.waitForRequest((r) => r.url().includes('/api/v1/history') && r.url().includes('width=1m'));
  await page.getByTestId('range-8h').click();
  await rollup;

  await page.getByTestId(`pen-choice-${pens[1]}`).uncheck();
  await expect(chart).toHaveAttribute('data-series', '1');
  await expect(page).toHaveURL(new RegExp(encodeURIComponent(pens[0])));
});

test('REQ-VIS-019: a faceplate shows the tag, its alarms and its command, and the command passes the confirm step', async ({ page }) => {
  await page.goto('/#/area/site');
  await expect(page.getByTestId('connection')).toHaveText('live', { timeout: 20_000 });
  await page.getByTestId(`tag-${feedback}`).getByRole('button', { name: 'Vent position' }).click();
  const faceplate = page.getByTestId('faceplate');
  await expect(faceplate).toBeVisible();
  await expect(faceplate.getByTestId('faceplate-trend')).toHaveAttribute('href', `#/trends/${feedback}`);
  await expect(page.getByTestId(`tag-${feedback}`)).toBeVisible();

  const control = faceplate.getByTestId(`command-${vent}`);
  await expect(control).toBeVisible({ timeout: 20_000 });
  const posts: string[] = [];
  page.on('request', (r) => {
    if (r.method() === 'POST' && r.url().endsWith('/api/v1/commands')) posts.push(r.url());
  });
  await control.getByTestId('setpoint-input').fill('30');
  await control.getByTestId('send-button').click();
  await expect(control.getByTestId('confirm-step')).toBeVisible();
  expect(posts).toEqual([]);
  await control.getByTestId('confirm-button').click();
  await expect(control.getByTestId('command-state')).toHaveAttribute('data-state', 'CONFIRMED', { timeout: 40_000 });
  expect(posts).toHaveLength(1);

  await page.getByTestId('nav-overview').click();
  await expect(faceplate).toHaveCount(0);
});

test('REQ-VIS-019: a faceplate of a tag no command targets says so', async ({ page }) => {
  await page.goto('/#/area/zone_1');
  await page.getByTestId('tag-zone_1.humidity').getByRole('button', { name: 'Humidity' }).click();
  await expect(page.getByTestId('faceplate').getByTestId('no-commands')).toBeVisible();
  await expect(page.getByTestId('faceplate-alarms')).toContainText('limit 90 %RH');
  await page.getByTestId('faceplate-close').click();
  await expect(page.getByTestId('faceplate')).toHaveCount(0);
});

test('REQ-VIS-020: a tag is named from its path with acronyms in capitals', async ({ page }) => {
  await page.goto('/#/area/zone_1');
  await expect(page.getByTestId('tag-zone_1.vpd').getByRole('button', { name: 'VPD' })).toBeVisible();
  await expect(page.getByTestId('tag-zone_1.air_temperature').getByRole('button', { name: 'Air temperature' })).toBeVisible();
});
