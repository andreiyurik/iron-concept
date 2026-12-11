import { expect, type Locator, type Page, test } from '@playwright/test';
import type { AlarmView, ServerMessage, TagState } from '../src/lib/types';

const bad = 'zone_2.humidity';
const suspect = 'zone_2.soil_moisture_tray_a';
const absent = 'zone_2.soil_moisture_tray_b';
const good = 'zone_1.humidity';
const alarmTag = 'site.outdoor_temperature';

function overridden(now: number): Record<string, TagState | null> {
  return {
    [bad]: { value: 61.5, quality: 'BAD', ts: now, clock_suspect: false },
    [suspect]: { value: 44, quality: 'UNCERTAIN', ts: now, clock_suspect: true },
    [absent]: null,
  };
}

function alarmOf(alarm: string, priority: number, unacknowledged: boolean): AlarmView {
  return {
    tag: alarmTag,
    alarm,
    priority,
    message: `Injected priority ${priority}`,
    cause: null,
    consequence: null,
    operator_action: null,
    state: unacknowledged ? 'UNACK_ACTIVE' : 'ACK_ACTIVE',
    active: true,
    unacknowledged,
    shelved_until: null,
    out_of_service: false,
    suppressed: false,
    annunciated: true,
  };
}

const injectedAlarms = [
  ...[1, 2, 3, 4].map((p) => alarmOf(`injected_p${p}`, p, true)),
  alarmOf('injected_acknowledged', 2, false),
];

function rewrite(message: ServerMessage): ServerMessage | null {
  if (message.type === 'snapshot') {
    return {
      ...message,
      tags: { ...message.tags, ...overridden(message.now) },
      alarms: [...(message.alarms ?? []), ...injectedAlarms],
    };
  }
  if ((message.type === 'tag' || message.type === 'unknown') && message.tag in overridden(0)) return null;
  return message;
}

async function injectStates(page: Page): Promise<void> {
  await page.routeWebSocket('**/api/v1/ws', (ws) => {
    const server = ws.connectToServer();
    server.onMessage((data) => {
      const changed = rewrite(JSON.parse(String(data)) as ServerMessage);
      if (changed) ws.send(JSON.stringify(changed));
    });
  });
}

async function resolved(page: Page, token: string): Promise<string> {
  return page.evaluate((name) => {
    const probe = document.createElement('span');
    probe.style.color = `var(${name})`;
    document.body.append(probe);
    const color = getComputedStyle(probe).color;
    probe.remove();
    return color;
  }, token);
}

async function style(locator: Locator, property: string): Promise<string> {
  return locator.evaluate((element, name) => getComputedStyle(element).getPropertyValue(name), property);
}

test("the login screen: the form, and the server's refusal shown in words", async ({ page }) => {
  await page.route('**/api/v1/session', (route) => route.fulfill({ status: 401, body: '{}' }));
  await page.goto('/');
  const form = page.getByTestId('login');
  await expect(form).toBeVisible();
  await form.getByLabel('User').fill('nobody');
  await form.getByLabel('Password').fill('not-the-password');
  await form.getByRole('button', { name: 'Log in' }).click();
  await expect(form.getByRole('alert')).not.toBeEmpty();
});

test.describe('states the server reports, injected into the live WebSocket', () => {
  test.beforeEach(async ({ page }) => {
    await injectStates(page);
    await page.goto('/');
    await expect(page.getByTestId('connection')).toHaveText('live', { timeout: 20_000 });
  });

  test('REQ-VIS-002: a BAD value is shown as a dash with a solid fault badge, never as a plausible number', async ({
    page,
  }) => {
    await expect(page.getByTestId(`value-${bad}`)).toHaveText('—');
    await expect(page.getByTestId(`tag-${bad}`)).not.toContainText('61.5');
    const badge = page.getByTestId(`quality-${bad}`);
    await expect(badge).toHaveText('BAD');
    const fault = await resolved(page, '--fault');
    expect(await style(badge, 'background-color')).toBe(fault);
    expect(await style(page.getByTestId(`tag-${bad}`), 'border-top-color')).toBe(fault);
  });

  test('REQ-VIS-006: normal state has no hue; UNCERTAIN, clock suspect, and no value are named in the fault color', async ({
    page,
  }) => {
    await expect(page.getByTestId(`quality-${good}`)).toHaveText('GOOD', { timeout: 20_000 });
    const fault = await resolved(page, '--fault');
    const neutral = await resolved(page, '--muted');

    expect(await style(page.getByTestId(`quality-${good}`), 'color')).toBe(neutral);
    expect(await style(page.getByTestId(`tag-${good}`), 'border-top-color')).toBe(await resolved(page, '--line'));
    expect(await style(page.getByTestId('connection'), 'color')).toBe(neutral);
    expect(await style(page.getByTestId(`sparkline-${good}`).locator('path'), 'stroke')).toBe(await resolved(page, '--trend'));

    await expect(page.getByTestId(`quality-${suspect}`)).toHaveText('UNCERTAIN');
    expect(await style(page.getByTestId(`quality-${suspect}`), 'color')).toBe(fault);
    await expect(page.getByTestId(`value-${suspect}`)).toHaveText('44');
    await expect(page.getByTestId(`suspect-${suspect}`)).toHaveText('CLOCK SUSPECT');
    expect(await style(page.getByTestId(`suspect-${suspect}`), 'color')).toBe(fault);

    await expect(page.getByTestId(`quality-${absent}`)).toHaveText('UNKNOWN');
    await expect(page.getByTestId(`value-${absent}`)).toHaveText('—');
    expect(await style(page.getByTestId(`quality-${absent}`), 'color')).toBe(fault);
  });

  test('REQ-VIS-007: each alarm priority has its own color and label; unacknowledged is filled, acknowledged outlined', async ({
    page,
  }) => {
    const tones: string[] = [];
    for (const p of [1, 2, 3, 4]) {
      const mark = page.getByTestId(`priority-${alarmTag}/injected_p${p}`);
      await expect(mark).toHaveText(`P${p}`);
      const tone = await resolved(page, `--p${p}`);
      expect(await style(mark, 'background-color')).toBe(tone);
      tones.push(tone);
    }
    expect(new Set(tones).size).toBe(4);
    expect(tones).not.toContain(await resolved(page, '--fault'));

    const acknowledged = page.getByTestId(`priority-${alarmTag}/injected_acknowledged`);
    await expect(acknowledged).toHaveText('P2');
    expect(await style(acknowledged, 'background-color')).toBe('rgba(0, 0, 0, 0)');
    expect(await style(acknowledged, 'border-left-color')).toBe(await resolved(page, '--p2'));
  });
});
