import { expect, type Page, test, type WebSocketRoute } from '@playwright/test';
import { contrast } from './contrast';
import type { ServerMessage, TagState } from '../src/lib/types';

const humidity = 'zone_1.humidity';
const ventRule = 'site.vent_setpoint.zone_1_hot';

test.beforeAll('the vent rule is in manual, so no automatic write competes with a test command', async ({ request }) => {
  const answer = await request.post('/api/v1/manual', { data: { scope: ventRule, manual: true } });
  expect(answer.ok()).toBe(true);
});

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
  await expect(mimic.locator('#pump')).toHaveClass(/state-on/, { timeout: 30_000 });
  await expect(mimic.locator('#pump')).toHaveClass(/state-off/, { timeout: 30_000 });
});

test('REQ-VIS-013: a value is in the mimic by the second frame after its message arrives', async ({ page }) => {
  const sockets: WebSocketRoute[] = [];
  await page.routeWebSocket('**/api/v1/ws', (ws) => {
    const server = ws.connectToServer();
    server.onMessage((data) => {
      const message = JSON.parse(String(data)) as ServerMessage;
      if (message.type !== 'tag' || message.tag !== humidity) ws.send(String(data));
    });
    sockets.push(ws);
  });
  await page.addInitScript((tag) => {
    const seen: { value: number; shown: string | null }[] = [];
    Object.assign(window, { seen });
    const Native = window.WebSocket;
    window.WebSocket = class extends Native {
      constructor(...args: ConstructorParameters<typeof WebSocket>) {
        super(...args);
        this.addEventListener('message', (event) => {
          const message = JSON.parse(String(event.data));
          if (message.type !== 'tag' || message.tag !== tag) return;
          const value = message.state.value as number;
          requestAnimationFrame(() =>
            requestAnimationFrame(() => seen.push({ value, shown: document.querySelector('#humidity-text')?.textContent ?? null })),
          );
        });
      }
    };
  }, humidity);
  await page.goto('/#/mimics');
  await expect(page.getByTestId('mimic').locator('#temperature')).toHaveText(/^\d+\.\d °C$/, { timeout: 20_000 });
  const values = [11.2, 47.6, 83.9];
  for (const value of values) {
    const state: TagState = { value, quality: 'GOOD', ts: Date.now(), clock_suspect: false };
    sockets[sockets.length - 1].send(JSON.stringify({ type: 'tag', tag: humidity, state }));
    await page.waitForTimeout(200);
  }
  const seen = () => page.evaluate(() => (window as unknown as { seen: { value: number; shown: string | null }[] }).seen);
  await expect.poll(async () => (await seen()).length).toBe(values.length);
  expect(await seen()).toEqual(values.map((value) => ({ value, shown: `${Math.round(value)} %RH` })));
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

test('REQ-VIS-013: before any message the first drawing names every bound value NO VALUE', async ({ page }) => {
  await page.routeWebSocket('**/api/v1/ws', () => {});
  await page.goto('/#/mimics');
  const mimic = page.getByTestId('mimic');
  await expect(mimic.locator('#humidity-text')).toHaveText('NO VALUE', { timeout: 20_000 });
  await expect(mimic.locator('#temperature')).toHaveText('NO VALUE');
  await expect(mimic.locator('#pump')).toHaveAttribute('data-quality', 'UNKNOWN');
});

test('leaving and reopening the mimic while values stream raises no error and draws live values again', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await page.goto('/#/mimics');
  const mimic = page.getByTestId('mimic');
  await expect(mimic.locator('#temperature')).toHaveText(/^\d+\.\d °C$/, { timeout: 20_000 });
  for (let i = 0; i < 10; i++) {
    await page.evaluate(() => (location.hash = '#/overview'));
    await page.evaluate(() => new Promise(requestAnimationFrame));
    await page.evaluate(() => (location.hash = '#/mimics'));
    await page.evaluate(() => new Promise(requestAnimationFrame));
  }
  await expect(mimic.locator('#temperature')).toHaveText(/^\d+\.\d °C$/);
  expect(errors).toEqual([]);
});

test('REQ-VIS-013: a tag with no value yet is named NO VALUE in a mimic', async ({ page }) => {
  await overrideHumidity(page, null);
  await page.goto('/#/mimics');
  await expect(page.getByTestId('mimic').locator('#humidity-text')).toHaveText('NO VALUE', { timeout: 20_000 });
  await expect(page.getByTestId('mimic').locator('#humidity')).toHaveAttribute('data-quality', 'UNKNOWN');
});

test('REQ-VIS-051: a mimic button carries the … of a control that asks first', async ({ page }) => {
  await page.goto('/#/mimics');
  await expect(page.locator('#vent-label')).toHaveText('VENT 40…', { timeout: 20_000 });
  await expect(page.locator('#zone-label')).toHaveText('Zone 1');
});

test('REQ-VIS-014: a mimic button asks for confirmation, and only Confirm sends the command to the Command Service', async ({
  page,
}) => {
  const sent: string[] = [];
  page.on('request', (r) => r.method() === 'POST' && r.url().endsWith('/api/v1/commands') && sent.push(r.postData() ?? ''));
  await page.goto('/#/mimics');
  await page.getByTestId('mimic').locator('#vent-open').click();
  const confirm = page.getByTestId('mimic-confirm');
  await expect(confirm).toContainText('Site · Vent setpoint');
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

test('REQ-VIS-029: unpainted text and currentColor take the theme ink, a fill set on the element or an ancestor is kept', async ({
  page,
}) => {
  const inks: string[] = [];
  for (const colorScheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme });
    await page.goto('/#/mimics');
    const mimic = page.getByTestId('mimic');
    await expect(mimic.locator('#temperature')).toHaveText(/^\d+\.\d °C$/, { timeout: 20_000 });
    const ink = await page.evaluate(() => getComputedStyle(document.body).color);
    const paint = (id: string, property: 'fill' | 'stroke') =>
      mimic.locator(`#${id}`).evaluate((element, name) => getComputedStyle(element).getPropertyValue(name), property);
    expect(await paint('zone-label', 'fill')).toBe(ink);
    expect(await paint('temperature', 'fill')).toBe(ink);
    expect(await paint('humidity-wall', 'stroke')).toBe(ink);
    expect(await paint('vent-face', 'fill')).toBe('rgb(243, 244, 246)');
    expect(await paint('vent-label', 'fill')).toBe('rgb(17, 24, 39)');
    expect(await paint('humidity', 'fill')).toBe('rgb(107, 114, 128)');
    expect(await paint('tile-copy', 'fill')).toBe('rgb(107, 114, 128)');
    expect(await paint('sky-panel', 'fill')).toContain('#sky');
    inks.push(ink);
  }
  expect(inks[0]).not.toBe(inks[1]);
});

test('REQ-VIS-030: the state and hue classes resolve per theme to fills that read on both page colours, and the ink reads on both states', async ({
  page,
}) => {
  for (const colorScheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme });
    await page.goto('/#/mimics');
    await expect(page.getByTestId('mimic').locator('svg')).toBeVisible({ timeout: 20_000 });
    const seen = await page.evaluate(() => {
      const svg = document.querySelector('[data-testid="mimic"] svg') as SVGSVGElement;
      const fillOf = (name: string) => {
        const probe = document.createElementNS('http://www.w3.org/2000/svg', 'rect');
        probe.setAttribute('class', name);
        svg.append(probe);
        const fill = getComputedStyle(probe).fill;
        probe.remove();
        return fill;
      };
      const background = (token: string) => {
        const probe = document.createElement('div');
        probe.style.background = `var(${token})`;
        document.body.append(probe);
        const color = getComputedStyle(probe).backgroundColor;
        probe.remove();
        return color;
      };
      const classes = ['state-on', 'state-off', 'fill-green-500', 'fill-red-500', 'fill-amber-500', 'fill-gray-400'];
      return {
        fills: Object.fromEntries(classes.map((name) => [name, fillOf(name)])),
        pages: [background('--surface'), background('--bg')],
        ink: getComputedStyle(document.body).color,
      };
    });
    const { fills, pages, ink } = seen;
    for (const name of ['state-on', 'fill-green-500', 'fill-red-500', 'fill-amber-500', 'fill-gray-400']) {
      for (const behind of pages) expect(contrast(fills[name], behind), `${name} on ${behind} in ${colorScheme}`).toBeGreaterThanOrEqual(3);
    }
    expect(contrast(fills['state-on'], fills['state-off']), `state-on against state-off in ${colorScheme}`).toBeGreaterThanOrEqual(3);
    for (const name of ['state-on', 'state-off']) expect(contrast(ink, fills[name]), `ink on ${name} in ${colorScheme}`).toBeGreaterThanOrEqual(3);
  }
});

test('a malformed escape in the mimic hash still renders the dashboard', async ({ page }) => {
  await page.goto('/#mimic/%E0%A4%A');
  await expect(page.getByTestId('mimic').locator('#temperature')).toHaveText(/^\d+\.\d °C$/, { timeout: 20_000 });
});

test('an older drawing answered after a newer one never replaces it', async ({ page }) => {
  let asked!: () => void;
  const firstAsked = new Promise<void>((resolve) => (asked = resolve));
  let delivered!: () => void;
  const staleDelivered = new Promise<void>((resolve) => (delivered = resolve));
  let calls = 0;
  await page.route('**/api/v1/mimics/overview', async (route) => {
    const call = ++calls;
    const original = await route.fetch();
    const marked = (await original.text()).replace('<svg ', `<svg id="${call === 1 ? 'stale' : 'fresh'}" `);
    if (call === 1) {
      asked();
      await new Promise((r) => setTimeout(r, 1500));
    }
    await route.fulfill({ response: original, body: marked });
    if (call === 1) delivered();
  });
  await page.routeWebSocket('**/api/v1/ws', (ws) => {
    const server = ws.connectToServer();
    server.onMessage((data) => {
      ws.send(String(data));
      if ((JSON.parse(String(data)) as ServerMessage).type !== 'hello') return;
      void firstAsked.then(() => ws.send(JSON.stringify({ type: 'dev', generation: 2, config: 'x', status: 'ok', diagnostics: [], message: null })));
    });
  });
  await page.goto('/#/mimics');
  const mimic = page.getByTestId('mimic');
  await expect(mimic.locator('svg#fresh')).toBeVisible({ timeout: 20_000 });
  await staleDelivered;
  await page.waitForTimeout(200);
  await expect(mimic.locator('svg#fresh')).toBeVisible();
  await expect(mimic.locator('svg#stale')).toHaveCount(0);
});

test('REQ-VIS-013: a quality text says BAD even when a value text of its tag is hidden, and stays empty only for a SIMULATED the value already says', async ({ page }) => {
  const texts = `<text id="beside" data-iron-quality="${humidity}" x="70" y="130">NO VALUE</text><text id="alone" data-iron-quality="site.outdoor_temperature" x="70" y="145">NO VALUE</text><text id="bad" data-iron-quality="zone_2.humidity" x="70" y="160">NO VALUE</text><g display="none"><text data-iron-tag="zone_2.humidity" data-iron-format="%d">--</text></g>`;
  await page.route('**/api/v1/mimics/overview', async (route) => {
    const response = await route.fetch();
    await route.fulfill({ response, body: (await response.text()).replace('</svg>', `${texts}</svg>`) });
  });
  const qualityFor = (tag: string) => (tag === 'zone_2.humidity' ? 'BAD' : 'UNCERTAIN');
  await page.routeWebSocket('**/api/v1/ws', (ws) => {
    const server = ws.connectToServer();
    server.onMessage((data) => {
      const message = JSON.parse(String(data)) as ServerMessage;
      if (message.type === 'snapshot') for (const [tag, state] of Object.entries(message.tags)) if (state) state.quality = qualityFor(tag);
      if (message.type === 'tag') message.state.quality = qualityFor(message.tag);
      ws.send(JSON.stringify(message));
    });
  });
  await page.goto('/#/mimics');
  const mimic = page.getByTestId('mimic');
  await expect(mimic.locator('#humidity-text')).toHaveText(/^\d+ %RH SIMULATED$/, { timeout: 20_000 });
  await expect(mimic.locator('#alone')).toHaveText('SIMULATED');
  await expect(mimic.locator('#beside')).toHaveText('');
  await expect(mimic.locator('#bad')).toHaveText('BAD');
  await expect(mimic.locator('#beside')).toHaveAttribute('data-quality', 'UNCERTAIN');
});
