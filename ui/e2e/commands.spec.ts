import { expect, test } from '@playwright/test';
import { mkdirSync } from 'node:fs';

const artifacts = process.env.IRON_E2E_ARTIFACTS ?? 'e2e-artifacts';
const vent = 'site.vent_setpoint';
const rule = `${vent}.zone_1_hot`;

test('REQ-CMD-023: the vent\'s rule is shown, and disabled into manual before it acts, so a person sets the vent', async ({ page }) => {
  await page.goto('/#/commands');
  const shown = page.getByTestId(`rule-${rule}`);
  await expect(shown).toContainText('AUTO', { timeout: 20_000 });
  await shown.getByRole('button', { name: 'Disable' }).click();
  await expect(page.locator(`[data-testid="manual-scope"][data-scope="${rule}"]`)).toBeVisible();
  await expect(shown).toContainText('MANUAL');
  const mode = shown.getByText('MANUAL', { exact: true });
  const inverted = await mode.evaluate((e) => [getComputedStyle(e).backgroundColor, getComputedStyle(document.body).color]);
  expect(inverted[0]).toBe(inverted[1]);
});

test('the vent: set to 40 %, confirmed by its feedback, and journaled', async ({ page }) => {
  mkdirSync(artifacts, { recursive: true });
  await page.goto('/#/commands');
  await expect(page.getByTestId('connection')).toHaveText('live', { timeout: 20_000 });
  const control = page.getByTestId(`command-${vent}`);
  await expect(control).toBeVisible({ timeout: 20_000 });
  await expect(control.getByTestId('feedback-value')).not.toHaveText('—', { timeout: 20_000 });

  await test.step('a setpoint passes a confirm step before anything is sent', async () => {
    await control.getByTestId('setpoint-input').fill('40');
    await control.getByTestId('send-button').click();
    const confirm = control.getByTestId('confirm-step');
    await expect(confirm).toContainText('40 %');
    await control.getByTestId('confirm-button').click();
    await expect(confirm).toHaveCount(0);
  });

  await test.step('REQ-CMD-008: the feedback tag reaches the setpoint and the command ends CONFIRMED', async () => {
    const state = control.getByTestId('command-state');
    await expect(state).toHaveAttribute('data-state', /^(ISSUED|DELIVERED|EXECUTED|CONFIRMED)$/);
    await expect(state).toHaveAttribute('data-state', 'CONFIRMED', { timeout: 35_000 });
    await expect(control.getByTestId('feedback-value')).toHaveText(/^(39|40|41)(\.\d+)? %$/, { timeout: 10_000 });
  });

  await test.step('REQ-CMD-002: the journal lists the command with its value and final state', async () => {
    const row = page.locator(`[data-testid="journal-row"][data-command="${vent}"][data-state="CONFIRMED"]`).first();
    await expect(row).toBeVisible();
    await expect(row.getByTestId('journal-value')).toHaveText('40');
    await page.screenshot({ path: `${artifacts}/vent-confirmed.png`, fullPage: true });
  });
});

test('a setpoint outside the limits is refused by the Command Service and nothing is sent', async ({ page }) => {
  await page.goto('/#/commands');
  const control = page.getByTestId(`command-${vent}`);
  await expect(control).toBeVisible({ timeout: 20_000 });
  await control.getByTestId('setpoint-input').fill('150');
  await control.getByTestId('send-button').click();
  await control.getByTestId('confirm-button').click();
  await expect(control.getByTestId('command-error')).toContainText('out_of_limits');
  await expect(control.getByTestId('command-state')).toHaveAttribute('data-state', 'REJECTED');
  const row = page.locator(`[data-testid="journal-row"][data-command="${vent}"][data-state="REJECTED"]`).first();
  await expect(row).toContainText('out_of_limits');
});

test('REQ-CMD-023: resuming automation leaves manual and sends nothing', async ({ page }) => {
  await page.goto('/#/commands');
  const held = page.locator(`[data-testid="manual-scope"][data-scope="${rule}"]`);
  await held.getByRole('button', { name: 'Resume automation' }).click();
  await expect(held).toHaveCount(0);
  await expect(page.getByTestId(`rule-${rule}`)).toContainText('AUTO');
  const byRule = page.locator('[data-testid="journal-row"]', { hasText: `rule:${rule}` });
  await expect(byRule).toHaveCount(0);
});

test('a 502 HTML answer leaves the outcome unknown and Confirm retries with the same request_id', async ({ page }) => {
  const requestIds: string[] = [];
  await page.route('**/api/v1/commands', async (route) => {
    if (route.request().method() !== 'POST') return route.continue();
    requestIds.push(route.request().postDataJSON().request_id);
    if (requestIds.length === 1) return route.fulfill({ status: 502, contentType: 'text/html', body: '<html>Bad Gateway</html>' });
    return route.abort();
  });
  await page.goto('/#/commands');
  const control = page.getByTestId(`command-${vent}`);
  await expect(control).toBeVisible({ timeout: 20_000 });
  await control.getByTestId('setpoint-input').fill('40');
  await control.getByTestId('send-button').click();
  await control.getByTestId('confirm-button').click();
  await expect(control.getByTestId('command-error')).toContainText('outcome is unknown');
  await control.getByTestId('confirm-button').click();
  await expect.poll(() => requestIds.length).toBe(2);
  expect(requestIds[1]).toBe(requestIds[0]);
});

test('the confirm step names the max step of a command that has one', async ({ page }) => {
  await page.route('**/api/v1/commands', async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    for (const def of body.definitions) if (def.command === vent) def.max_step = 50;
    await route.fulfill({ response, json: body });
  });
  await page.goto('/#/commands');
  const control = page.getByTestId(`command-${vent}`);
  await expect(control).toBeVisible({ timeout: 20_000 });
  await control.getByTestId('setpoint-input').fill('40');
  await control.getByTestId('send-button').click();
  await expect(control.getByTestId('confirm-step')).toContainText('max step 50');
});
