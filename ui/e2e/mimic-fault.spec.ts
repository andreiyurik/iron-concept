import { expect, type Locator, type Page, test } from '@playwright/test';
import type { ServerMessage } from '../src/lib/types';

const humidity = 'zone_1.humidity';

async function badHumidity(page: Page): Promise<void> {
  await page.routeWebSocket('**/api/v1/ws', (ws) => {
    const server = ws.connectToServer();
    server.onMessage((data) => {
      const message = JSON.parse(String(data)) as ServerMessage;
      if (message.type === 'snapshot') {
        const bad = { value: 61.5, quality: 'BAD' as const, ts: Date.now(), clock_suspect: false };
        ws.send(JSON.stringify({ ...message, tags: { ...message.tags, [humidity]: bad } }));
      } else if (!((message.type === 'tag' || message.type === 'unknown') && message.tag === humidity)) {
        ws.send(JSON.stringify(message));
      }
    });
  });
}

async function faultColor(page: Page): Promise<string> {
  return page.evaluate(() => {
    const probe = document.createElement('span');
    probe.style.color = 'var(--fault)';
    document.body.append(probe);
    const color = getComputedStyle(probe).color;
    probe.remove();
    return color;
  });
}

const strokeOf = (target: Locator) =>
  target.evaluate((element) => {
    const style = getComputedStyle(element);
    return {
      fill: style.fill,
      stroke: style.stroke,
      dashed: style.strokeDasharray !== 'none' && style.strokeDasharray !== '',
      width: parseFloat(style.strokeWidth),
    };
  });

test('REQ-VIS-013: a BAD level fill and a BAD symbol part are drawn with a dashed stroke in the fault colour and no fill, the text names BAD in the fault colour', async ({ page }) => {
  await badHumidity(page);
  await page.goto('/#/mimics');
  const mimic = page.getByTestId('mimic');
  await expect(mimic.locator('#humidity-text')).toHaveText('BAD', { timeout: 20_000 });
  const fault = await faultColor(page);
  for (const id of ['humidity', 'part-body']) {
    const look = await strokeOf(mimic.locator(`#${id}`));
    expect(look, id).toMatchObject({ fill: 'none', stroke: fault, dashed: true });
    expect(look.width, id).toBeGreaterThanOrEqual(2);
  }
  const text = await strokeOf(mimic.locator('#humidity-text'));
  expect(text.fill).toBe(fault);
  expect(text.stroke).toBe('none');
});

test('REQ-VIS-013: before any value arrives every bound shape, including one that had no stroke, is a dashed fault stroke with no fill and its text says NO VALUE', async ({ page }) => {
  await page.routeWebSocket('**/api/v1/ws', () => {});
  await page.goto('/#/mimics');
  const mimic = page.getByTestId('mimic');
  await expect(mimic.locator('#humidity-text')).toHaveText('NO VALUE', { timeout: 20_000 });
  const fault = await faultColor(page);
  for (const id of ['pump', 'humidity', 'part-body', 'temperature-swatch']) {
    expect(await strokeOf(mimic.locator(`#${id}`)), id).toMatchObject({ fill: 'none', stroke: fault, dashed: true });
  }
});
