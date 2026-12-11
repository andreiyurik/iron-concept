import { expect, test } from '@playwright/test';
import { mkdirSync } from 'node:fs';

const artifacts = process.env.IRON_E2E_ARTIFACTS ?? 'e2e-artifacts';
const temperature = 'zone_1.air_temperature';
const alarm = `${temperature}/high`;

test('the greenhouse dashboard: every tag, live values, a trend, an alarm raised and acknowledged', async ({ page, request }) => {
  mkdirSync(artifacts, { recursive: true });
  await page.goto('/#/area/zone_1');
  await expect(page.getByTestId('connection')).toHaveText('live', { timeout: 20_000 });

  await test.step('REQ-VIS-001, REQ-VIS-021: every area screen renders every configured tag of its area', async () => {
    const tags = (await (await request.get('/api/v1/tags')).json()).tags as { path: string; area: string }[];
    expect(tags.length).toBe(15);
    for (const area of new Set(tags.map((t) => t.area))) {
      await page.goto(`/#/area/${area}`);
      for (const tag of tags.filter((t) => t.area === area)) {
        await expect(page.getByTestId(`tag-${tag.path}`)).toBeVisible();
      }
    }
    await page.goto('/#/area/zone_1');
  });

  await test.step('values from the simulator change live, with their quality', async () => {
    const value = page.getByTestId(`value-${temperature}`);
    await expect(value).not.toHaveText('—', { timeout: 20_000 });
    const first = await value.textContent();
    await expect(value).not.toHaveText(first ?? '', { timeout: 20_000 });
    await expect(page.getByTestId(`quality-${temperature}`)).toHaveText('GOOD');
  });

  await test.step('REQ-HIS-002: a trend from the historian, drawn as steps', async () => {
    const line = page.getByTestId(`sparkline-${temperature}`).locator('svg');
    await expect(line).toHaveAttribute('data-points', /^([2-9]|\d{2,})$/, { timeout: 20_000 });
    const d = await line.locator('path').getAttribute('d');
    expect(d).toMatch(/^M[\d.]+ [\d.]+ H[\d.]+( V[\d.]+ H[\d.]+)+/);
  });

  await test.step('REQ-API-009: an alarm is raised and acknowledged from the alarm summary, in operator words', async () => {
    await page.getByTestId('nav-alarms').click();
    const row = page.getByTestId(`alarm-${alarm}`);
    await expect(page.getByTestId(`alarm-state-${alarm}`)).toHaveText('Active, unacknowledged', { timeout: 30_000 });
    await expect(row).toBeVisible();
    await expect(row).not.toContainText('UNACK_ACTIVE');
    await page.screenshot({ path: `${artifacts}/dashboard-alarm.png` });
    await page.getByRole('button', { name: `Acknowledge ${temperature} high` }).click();
    await expect(page.getByTestId(`alarm-state-${alarm}`)).toHaveText('Active, acknowledged');
    await expect(page.getByTestId(`ack-${alarm}`)).toHaveCount(0);
    const listed = (await (await request.get('/api/v1/alarms')).json()).alarms as { tag: string; alarm: string; state: string }[];
    expect(listed.find((a) => a.tag === temperature && a.alarm === 'high')?.state).toBe('ACK_ACTIVE');
  });
});
