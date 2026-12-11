import { expect, type Page, test } from '@playwright/test';
import type { ServerMessage, TagState } from '../src/lib/types';

const humidity = 'zone_1.humidity';

async function overrideHumidity(page: Page, state: TagState | null): Promise<void> {
  const rewrite = (message: ServerMessage): ServerMessage | null => {
    if (message.type === 'snapshot') return { ...message, tags: { ...message.tags, [humidity]: state } };
    if ((message.type === 'tag' || message.type === 'unknown') && message.tag === humidity) return null;
    return message;
  };
  await page.routeWebSocket('**/api/v1/ws', (ws) => {
    const server = ws.connectToServer();
    server.onMessage((data) => {
      const changed = rewrite(JSON.parse(String(data)) as ServerMessage);
      if (changed) ws.send(JSON.stringify(changed));
    });
  });
}

test('a mimic shows live values, colors, fills and classes from the tags it binds', async ({ page }) => {
  await page.goto('/#/mimics');
  const mimic = page.getByTestId('mimic');
  await expect(mimic.locator('#temperature')).toHaveText(/^\d+\.\d °C$/, { timeout: 20_000 });
  await expect(mimic.locator('#temperature-swatch')).toHaveAttribute('style', /fill: rgb\(/);
  await expect(mimic.locator('#humidity-text')).toHaveText(/^\d+ %RH$/);
  const full = 98;
  await expect(mimic.locator('#humidity')).not.toHaveAttribute('height', String(full));
  await expect(mimic.locator('#pump')).toHaveClass(/fill-green-500/, { timeout: 30_000 });
  await expect(mimic.locator('#pump')).toHaveClass(/fill-gray-400/, { timeout: 30_000 });
});

test('REQ-VIS-013: a BAD tag in a mimic is named in text and drawn as a fault, never as a plausible number', async ({
  page,
}) => {
  await overrideHumidity(page, { value: 61.5, quality: 'BAD', ts: Date.now(), clock_suspect: false });
  await page.goto('/#/mimics');
  const mimic = page.getByTestId('mimic');
  await expect(mimic.locator('#humidity-text')).toHaveText('BAD', { timeout: 20_000 });
  await expect(mimic.locator('#humidity-text')).not.toContainText('61');
  await expect(mimic.locator('#humidity')).toHaveAttribute('data-quality', 'BAD');
  await expect(mimic.locator('#humidity')).toHaveAttribute('height', '98');
});

test('REQ-VIS-013: a tag with no value yet is named NO VALUE in a mimic', async ({ page }) => {
  await overrideHumidity(page, null);
  await page.goto('/#/mimics');
  await expect(page.getByTestId('mimic').locator('#humidity-text')).toHaveText('NO VALUE', { timeout: 20_000 });
  await expect(page.getByTestId('mimic').locator('#humidity')).toHaveAttribute('data-quality', 'UNKNOWN');
});

test('REQ-VIS-014: a mimic button asks for confirmation, and only Confirm sends the command to the Command Service', async ({
  page,
}) => {
  const sent: string[] = [];
  page.on('request', (r) => r.method() === 'POST' && r.url().endsWith('/api/v1/commands') && sent.push(r.postData() ?? ''));
  await page.goto('/#/mimics');
  await page.getByTestId('mimic').locator('#vent-open').click();
  const confirm = page.getByTestId('mimic-confirm');
  await expect(confirm).toContainText('site.vent_setpoint');
  await expect(confirm).toContainText('40');
  expect(sent).toEqual([]);
  await confirm.getByTestId('mimic-confirm-button').click();
  await expect(page.getByTestId('mimic-command-state')).toHaveAttribute('data-state', 'CONFIRMED', { timeout: 40_000 });
  expect(sent).toHaveLength(1);
  expect(JSON.parse(sent[0])).toMatchObject({ command: 'site.vent_setpoint', value: 40, confirmed: true });
});

test('REQ-VIS-014: after a network failure Confirm stays and the retry carries the same request_id', async ({ page }) => {
  const requestIds: string[] = [];
  let aborted = false;
  await page.route('**/api/v1/commands', async (route) => {
    if (route.request().method() !== 'POST') return route.continue();
    requestIds.push((JSON.parse(route.request().postData() ?? '{}') as { request_id: string }).request_id);
    if (!aborted) {
      aborted = true;
      return route.abort();
    }
    return route.continue();
  });
  await page.goto('/#/mimics');
  await page.getByTestId('mimic').locator('#vent-open').click();
  const button = page.getByTestId('mimic-confirm-button');
  await button.click();
  await expect(page.getByTestId('mimic-command-error')).toContainText('No answer from the server');
  await expect(button).toBeVisible();
  await button.click();
  await expect(page.getByTestId('mimic-command-state')).toHaveAttribute('data-state', 'CONFIRMED', { timeout: 40_000 });
  expect(requestIds).toHaveLength(2);
  expect(requestIds[1]).toBe(requestIds[0]);
});

test('a malformed escape in the mimic hash still renders the dashboard', async ({ page }) => {
  await page.goto('/#mimic/%E0%A4%A');
  await expect(page.getByTestId('mimic').locator('#temperature')).toHaveText(/^\d+\.\d °C$/, { timeout: 20_000 });
});
