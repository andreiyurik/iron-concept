import { expect, test } from '@playwright/test';
import { mkdirSync } from 'node:fs';

const artifacts = process.env.IRON_E2E_ARTIFACTS ?? 'e2e-artifacts';
const temperature = 'zone_1.air_temperature';
const alarm = `${temperature}/high`;

test('the greenhouse dashboard: every tag, live values, a trend, an alarm raised and acknowledged', async ({ page, request }) => {
  mkdirSync(artifacts, { recursive: true });
  await page.goto('/');
  await expect(page.getByTestId('connection')).toHaveText('live', { timeout: 20_000 });

  await test.step('REQ-VIS-001: the auto-dashboard renders every configured tag', async () => {
    const tags = (await (await request.get('/api/v1/tags')).json()).tags as { path: string }[];
    expect(tags.length).toBe(15);
    for (const tag of tags) {
      await expect(page.getByTestId(`tag-${tag.path}`)).toBeVisible();
    }
  });

  await test.step('values from the simulator change live, with their quality', async () => {
    const value = page.getByTestId(`value-${temperature}`);
    await expect(value).not.toHaveText('—', { timeout: 20_000 });
    const first = await value.textContent();
    await expect(value).not.toHaveText(first ?? '', { timeout: 20_000 });
    await expect(page.getByTestId(`quality-${temperature}`)).toHaveText('GOOD');
    await expect(page.getByTestId('quality-zone_2.air_temperature')).toHaveText('unknown');
    await expect(page.getByTestId('value-zone_2.air_temperature')).toHaveText('—');
  });

  await test.step('REQ-HIS-002: a trend from the historian, drawn as steps', async () => {
    const line = page.getByTestId(`sparkline-${temperature}`).locator('svg');
    await expect(line).toHaveAttribute('data-points', /^([2-9]|\d{2,})$/, { timeout: 20_000 });
    const d = await line.locator('path').getAttribute('d');
    expect(d).toMatch(/^M[\d.]+ [\d.]+ H[\d.]+( V[\d.]+ H[\d.]+)+/);
  });

  await test.step('REQ-API-009: an alarm is raised and acknowledged from the dashboard', async () => {
    const row = page.getByTestId(`alarm-${alarm}`);
    await expect(page.getByTestId(`alarm-state-${alarm}`)).toHaveText('UNACK_ACTIVE', { timeout: 30_000 });
    await expect(row).toBeVisible();
    await page.screenshot({ path: `${artifacts}/dashboard-alarm.png`, fullPage: true });
    await page.getByRole('button', { name: `Acknowledge ${temperature} high` }).click();
    await expect(page.getByTestId(`alarm-state-${alarm}`)).toHaveText('ACK_ACTIVE');
    await expect(page.getByTestId(`ack-${alarm}`)).toHaveCount(0);
    const listed = (await (await request.get('/api/v1/alarms')).json()).alarms as { tag: string; alarm: string; state: string }[];
    expect(listed.find((a) => a.tag === temperature && a.alarm === 'high')?.state).toBe('ACK_ACTIVE');
    await page.screenshot({ path: `${artifacts}/dashboard.png`, fullPage: true });
  });
});
