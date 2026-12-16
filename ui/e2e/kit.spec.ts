import { expect, type Page, test } from '@playwright/test';
import { contrast } from './contrast';
import { copyExample, type DevSite, runDev } from './devsite';

let site: DevSite;

test.beforeAll(async () => {
  site = await runDev(copyExample('pump_station'));
});

test.afterAll(async () => {
  await site.stop();
});

async function gallery(page: Page, part = ''): Promise<void> {
  await page.goto(`${site.base}/#/kit${part}`);
  await expect(page.getByTestId('specimen').first()).toBeVisible({ timeout: 20_000 });
}

test('the kit gallery exists only under iron dev', async ({ page }) => {
  await page.goto('/#/kit');
  await expect(page.getByTestId('screen-kit')).toBeVisible();
  await expect(page.getByTestId('specimen')).toHaveCount(0);
  await gallery(page);
  await expect(page.getByTestId('specimen')).toHaveCount(4);
  await gallery(page, '/layout');
  await expect(page.getByTestId('specimen')).toHaveCount(2);
});

test('a disabled button, icon button, menu, number field and toggle fire nothing', async ({ page }) => {
  await gallery(page);
  const clicks = page.getByTestId('button-clicks').first();
  await page.getByRole('button', { name: 'primary sm' }).first().click();
  await expect(clicks).toHaveText('1');
  await page.getByRole('button', { name: 'Disabled', exact: true }).first().click({ force: true });
  await page.getByRole('button', { name: 'Redo' }).first().click({ force: true });
  await expect(clicks).toHaveText('1');
  await page.getByRole('button', { name: 'Menu disabled' }).first().click({ force: true });
  await expect(page.getByRole('menu')).toHaveCount(0);
  const disabledNumber = page.getByRole('textbox', { name: 'Disabled number' }).first();
  await expect(disabledNumber).toBeDisabled();
  await expect(page.getByRole('button', { name: 'Increase Disabled number' }).first()).toBeDisabled();
  const toggle = page.getByRole('switch', { name: 'Disabled', exact: true }).first();
  await toggle.click({ force: true });
  await expect(toggle).not.toBeChecked();
});

test('a tooltip shows on keyboard focus with its shortcut, hides on blur and on Escape', async ({ page }) => {
  await gallery(page);
  const undo = page.getByRole('button', { name: 'Undo' }).first();
  await expect(page.getByRole('tooltip')).toHaveCount(0);
  await undo.focus();
  const tip = page.getByRole('tooltip', { name: /Undo/ }).first();
  await expect(tip).toBeVisible();
  await expect(tip).toContainText('Ctrl+Z');
  await expect(undo).toHaveAttribute('aria-describedby', (await tip.getAttribute('id')) ?? '');
  await page.keyboard.press('Escape');
  await expect(tip).toBeHidden();
  await undo.blur();
  await undo.focus();
  await expect(tip).toBeVisible();
  await undo.blur();
  await expect(tip).toBeHidden();
});

test('a menu opens from the keyboard, skips disabled items and separators, wraps, closes on Escape and Tab, and returns focus', async ({ page }) => {
  await gallery(page);
  const trigger = page.getByRole('button', { name: 'Arrange' }).first();
  const item = (name: string) => page.getByRole('menu').getByRole(name === 'Snap to grid' || name === 'Show guides' ? 'menuitemcheckbox' : 'menuitem', { name });
  await trigger.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('menu')).toBeVisible();
  await expect(trigger).toHaveAttribute('aria-expanded', 'true');
  await expect(item('Copy')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(item('Snap to grid')).toBeFocused();
  await expect(item('Snap to grid')).toHaveAttribute('aria-checked', 'true');
  await page.keyboard.press('End');
  await expect(item('Delete')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(item('Copy')).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(item('Delete')).toBeFocused();
  await page.keyboard.press('Home');
  await expect(item('Copy')).toBeFocused();
  await expect(item('Paste')).toHaveAttribute('aria-disabled', 'true');
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toHaveCount(0);
  await expect(trigger).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(item('Delete')).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(page.getByRole('menu')).toHaveCount(0);
  await page.keyboard.press('Shift+Tab');
  await trigger.focus();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('menu-said').first()).toHaveText('copy');
  await expect(page.getByRole('menu')).toHaveCount(0);
  await expect(trigger).toBeFocused();
  await trigger.click();
  await page.getByRole('menuitem', { name: 'Paste' }).click({ force: true });
  await expect(page.getByRole('menu')).toBeVisible();
  await page.mouse.click(5, 5);
  await expect(page.getByRole('menu')).toHaveCount(0);
});

test('tabs: arrows move and select, skip a disabled tab, wrap, Home and End jump, and the panel follows', async ({ page }) => {
  await gallery(page);
  const tab = (name: string) => page.getByRole('tab', { name }).first();
  await tab('Geometry').focus();
  await page.keyboard.press('ArrowRight');
  await expect(tab('Style')).toBeFocused();
  await expect(tab('Style')).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByRole('tabpanel').first()).toHaveText('Panel: style');
  await page.keyboard.press('ArrowRight');
  await expect(tab('Binding')).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('ArrowRight');
  await expect(tab('Geometry')).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(tab('Binding')).toBeFocused();
  await page.keyboard.press('Home');
  await expect(tab('Geometry')).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('End');
  await expect(tab('Binding')).toHaveAttribute('aria-selected', 'true');
  await expect(tab('Binding')).toHaveAttribute('tabindex', '0');
  await expect(tab('Geometry')).toHaveAttribute('tabindex', '-1');
  await expect(tab('Locked')).toBeDisabled();
});

test('a segmented control moves with the arrows and skips a disabled segment', async ({ page }) => {
  await gallery(page);
  const group = page.getByRole('radiogroup', { name: 'Mode md' }).first();
  await expect(group.getByRole('radio', { name: 'Edit' })).toBeChecked();
  await group.getByRole('radio', { name: 'Edit' }).focus();
  await page.keyboard.press('ArrowRight');
  await expect(group.getByRole('radio', { name: 'Run' })).toBeChecked();
  await expect(group.getByRole('radio', { name: 'Run' })).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(group.getByRole('radio', { name: 'Edit' })).toBeChecked();
});

test('a number field steps by its step, by ten with Shift, clamps at its limits, and refuses text and out-of-range entries', async ({ page }) => {
  await gallery(page);
  const input = page.getByRole('textbox', { name: 'Speed md' }).first();
  const field = input.locator('xpath=ancestor::span[contains(@class,"k-field")][1]');
  await expect(input).toHaveValue('42.5');
  await input.focus();
  await page.keyboard.press('ArrowUp');
  await expect(input).toHaveValue('43');
  await page.keyboard.press('Shift+ArrowUp');
  await expect(input).toHaveValue('48');
  await page.keyboard.press('ArrowDown');
  await expect(input).toHaveValue('47.5');
  await page.getByRole('button', { name: 'Increase Speed md' }).first().click();
  await expect(input).toHaveValue('48');
  await input.fill('abc');
  await page.keyboard.press('Enter');
  await expect(field).toHaveAttribute('aria-invalid', 'true');
  await expect(page.getByRole('alert').filter({ hasText: 'Enter a number' }).first()).toBeVisible();
  await input.fill('5000');
  await page.keyboard.press('Enter');
  await expect(field).toHaveAttribute('aria-invalid', 'true');
  await expect(page.getByRole('alert').filter({ hasText: 'Allowed 0 to 3000' }).first()).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(input).toHaveValue('48');
  await expect(field).not.toHaveAttribute('aria-invalid', 'true');
  await input.fill('0,5');
  await page.keyboard.press('Enter');
  await expect(input).toHaveValue('0.5');
  await page.keyboard.press('ArrowDown');
  await expect(input).toHaveValue('0');
  await page.keyboard.press('ArrowDown');
  await expect(input).toHaveValue('0');
});

test('a checkbox and a toggle flip with Space and report their state to assistive technology', async ({ page }) => {
  await gallery(page);
  const box = page.getByRole('checkbox', { name: 'Unchecked' }).first();
  await box.focus();
  await page.keyboard.press('Space');
  await expect(box).toBeChecked();
  await expect(page.getByRole('checkbox', { name: 'Mixed' }).first()).toHaveJSProperty('indeterminate', true);
  const toggle = page.getByRole('switch', { name: 'On', exact: true }).first();
  await expect(toggle).toBeChecked();
  await toggle.focus();
  await page.keyboard.press('Space');
  await expect(toggle).not.toBeChecked();
});

const PRIMARY_FILL_FLOOR = { light: 3, dark: 2.7 };

for (const colorScheme of ['light', 'dark'] as const) {
  test(`REQ-VIS-027: the engineering accent meets contrast on every surface, with its text, and the control borders and body text are legible (${colorScheme})`, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    await gallery(page);
    const colours = await page.evaluate(() => {
      const scope = document.querySelector('[data-chrome="engineering"]') as HTMLElement;
      const probe = document.createElement('i');
      scope.append(probe);
      const resolve = (token: string) => {
        probe.style.color = `var(${token})`;
        return getComputedStyle(probe).color;
      };
      const tokens = ['--bg', '--surface', '--surface-2', '--surface-raised', '--field', '--text', '--muted', '--accent', '--accent-hover', '--accent-active', '--accent-text', '--accent-text-hover', '--accent-fill-border', '--accent-fill', '--accent-fill-hover', '--accent-fill-active', '--on-accent', '--border-control', '--focus'];
      const found = Object.fromEntries(tokens.map((token) => [token, resolve(token)]));
      probe.remove();
      return found;
    });
    const surfaceNames = ['--bg', '--surface', '--surface-2', '--surface-raised'];
    const surfaces = surfaceNames.map((token) => colours[token]);
    const ratios: Record<string, number> = {};
    for (const token of ['--accent', '--accent-hover', '--accent-active', '--focus']) {
      for (const [index, surface] of surfaces.entries()) {
        const ratio = contrast(colours[token], surface);
        ratios[`${token} on ${['--bg', '--surface', '--surface-2', '--surface-raised'][index]}`] = ratio;
        expect(ratio, `${token} against ${surface}`).toBeGreaterThanOrEqual(3);
      }
    }
    for (const token of ['--accent-text', '--accent-text-hover']) {
      for (const [index, surface] of [...surfaces, colours['--field']].entries()) {
        const name = [...surfaceNames, '--field'][index];
        const ratio = contrast(colours[token], surface);
        ratios[`${token} on ${name}`] = ratio;
        expect(ratio, `${token} as text on ${name}`).toBeGreaterThanOrEqual(4.5);
      }
    }
    for (const [index, surface] of surfaces.entries()) {
      const fill = contrast(colours['--accent-fill'], surface);
      const boundary = contrast(colours['--accent-fill-border'], surface);
      ratios[`primary fill on ${surfaceNames[index]}`] = fill;
      ratios[`primary boundary on ${surfaceNames[index]}`] = boundary;
      expect(fill, `primary fill on ${surfaceNames[index]} has its recorded floor`).toBeGreaterThanOrEqual(PRIMARY_FILL_FLOOR[colorScheme]);
      expect(boundary, `primary boundary on ${surfaceNames[index]}`).toBeGreaterThanOrEqual(3);
    }
    for (const token of ['--accent-fill', '--accent-fill-hover', '--accent-fill-active']) {
      const ratio = contrast(colours['--on-accent'], colours[token]);
      ratios[`--on-accent on ${token}`] = ratio;
      expect(ratio, `--on-accent against ${token}`).toBeGreaterThanOrEqual(4.5);
    }
    for (const [index, surface] of [...surfaces, colours['--field']].entries()) {
      const text = contrast(colours['--text'], surface);
      const muted = contrast(colours['--muted'], surface);
      const border = contrast(colours['--border-control'], surface);
      const name = [...['--bg', '--surface', '--surface-2', '--surface-raised'], '--field'][index];
      ratios[`--text on ${name}`] = text;
      ratios[`--muted on ${name}`] = muted;
      ratios[`--border-control on ${name}`] = border;
      expect(text, `--text on ${name}`).toBeGreaterThanOrEqual(4.5);
      expect(muted, `--muted on ${name}`).toBeGreaterThanOrEqual(4.5);
      expect(border, `--border-control on ${name}`).toBeGreaterThanOrEqual(3);
    }
    ratios['--accent-fill on --surface'] = contrast(colours['--accent-fill'], colours['--surface']);
    console.log(JSON.stringify({ colorScheme, colours, ratios: Object.fromEntries(Object.entries(ratios).map(([k, v]) => [k, Number(v.toFixed(2))])) }));
  });
}

test('REQ-VIS-006: outside the engineering scope the accent tokens are grey, so an operator screen shows no hue', async ({ page }) => {
  await page.goto('/#/overview');
  const resolved = await page.evaluate(() => {
    const probe = document.createElement('i');
    document.body.append(probe);
    const pick = (token: string) => {
      probe.style.color = `var(${token})`;
      return getComputedStyle(probe).color;
    };
    const values = { accent: pick('--accent'), fill: pick('--accent-fill'), focus: pick('--focus'), text: pick('--text') };
    probe.remove();
    return values;
  });
  expect(resolved.accent).toBe(resolved.text);
  expect(resolved.fill).toBe(resolved.text);
  expect(resolved.focus).toBe(resolved.text);
});
