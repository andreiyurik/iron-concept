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
  await expect(control.getByTestId('feedback-value')).toHaveText(/\d/, { timeout: 20_000 });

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

test('REQ-VIS-050: a setpoint outside the limits is refused at the field with the limits named, before any Confirm', async ({ page }) => {
  await page.goto('/#/commands');
  const control = page.getByTestId(`command-${vent}`);
  await expect(control).toBeVisible({ timeout: 20_000 });
  await control.getByTestId('setpoint-input').fill('150');
  await control.getByTestId('send-button').click();
  await expect(control.getByTestId('command-error')).toHaveText('Enter a value from 0 % to 100 %.');
  await expect(control.getByTestId('confirm-step')).toHaveCount(0);
  await control.getByTestId('setpoint-input').fill('100');
  await expect(control.getByTestId('command-error')).toHaveCount(0);
  await control.getByTestId('send-button').click();
  await expect(control.getByTestId('confirm-step')).toContainText('100 %');
});

test('REQ-VIS-049: the journal and the dialog give a reason as a sentence, and the code is in the details', async ({ page }) => {
  await page.goto('/#/commands');
  const data = { command: vent, value: 150, request_id: 'bare-code', confirmed: true };
  expect((await page.request.post('/api/v1/commands', { data })).status()).toBe(422);
  const said = 'The value is outside the limits of this command.';
  await expect(page.getByTestId(`command-${vent}`).getByTestId('command-state')).toContainText(said, { timeout: 10_000 });
  const row = page.locator(`[data-testid="journal-row"][data-command="${vent}"][data-state="REJECTED"]`).first();
  await expect(row).toContainText(said);
  await expect(row.getByText('out_of_limits')).toBeHidden();
  await row.getByText(said).click();
  await expect(row.getByText('out_of_limits')).toBeVisible();
  await expect(row.getByText('the value is outside the limits 0 to 100 of this command')).toBeVisible();
});

test('REQ-VIS-049: an unknown outcome reads in the dialog as it reads in the journal', async ({ page }) => {
  const explanation = 'the words of the server for an unknown outcome';
  await page.request.post('/api/v1/commands', { data: { command: vent, value: 150, request_id: 'one-text', confirmed: true } });
  await page.route('**/api/v1/commands', async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    body.commands = [{ ...body.commands[0], state: 'FAILED', final: true, outcome_unknown: true, reason: 'outcome_unknown', explanation }];
    await route.fulfill({ response, json: body });
  });
  await page.goto('/#/commands');
  const said = 'The words of the server for an unknown outcome.';
  await expect(page.getByTestId('journal-row')).toContainText(said, { timeout: 20_000 });
  const control = page.getByTestId(`command-${vent}`);
  await expect(control.getByTestId('command-state')).toContainText(`outcome unknown. ${said}`);
  await control.getByTestId('setpoint-input').fill('150');
  await control.getByTestId('send-button').click();
  await expect(control.getByTestId('command-error')).toContainText('Enter a value from');
  await expect(control.getByTestId('command-state')).toContainText(`outcome unknown. ${said}`);
});

test('REQ-VIS-049: a refusal is told once, and its sentence returns when the banner speaks of something else', async ({ page }) => {
  await page.route('**/api/v1/commands', async (route) => {
    if (route.request().method() !== 'POST') return route.continue();
    return route.continue({ postData: JSON.stringify({ ...route.request().postDataJSON(), value: 150 }) });
  });
  await page.goto('/#/commands');
  const control = page.getByTestId(`command-${vent}`);
  await control.getByTestId('setpoint-input').fill('40');
  await control.getByTestId('send-button').click();
  await control.getByTestId('confirm-button').click();
  await expect(control.getByTestId('command-error')).toContainText('outside the limits 0 to 100');
  await expect(control.getByTestId('command-state')).toHaveAttribute('data-state', 'REJECTED');
  await expect(control.getByTestId('command-state')).not.toContainText('limits');
  await control.getByTestId('setpoint-input').fill('150');
  await control.getByTestId('send-button').click();
  await expect(control.getByTestId('command-error')).toContainText('Enter a value from');
  await expect(control.getByTestId('command-state')).toContainText('The value is outside the limits of this command.');
});

test.describe('a browser set to American English', () => {
  test.use({ locale: 'en-US' });

  test('REQ-VIS-052: times are on a 24-hour clock, with the date when it is not today', async ({ page }) => {
    const yesterday = Date.now() - 24 * 3_600_000;
    await page.request.post('/api/v1/commands', { data: { command: vent, value: 150, request_id: 'clock-1', confirmed: true } });
    await page.route('**/api/v1/commands', async (route) => {
      const response = await route.fetch();
      const body = await response.json();
      body.commands[1] = { ...body.commands[0], id: 'cmd-yesterday', issued_at: yesterday };
      await route.fulfill({ response, json: body });
    });
    await page.goto('/#/commands');
    const times = page.locator('[data-testid="journal-row"] td:first-child');
    await expect(times.nth(0)).toHaveText(/^\d\d:\d\d:\d\d$/);
    await expect(times.nth(1)).toHaveText(/^\d{4}-\d\d-\d\d \d\d:\d\d:\d\d$/);
    await expect(page.locator('main')).not.toContainText(/\d [AP]M/);
  });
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
