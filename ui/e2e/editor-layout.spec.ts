import { expect, test, type Page } from '@playwright/test';
import type { DevSite } from './devsite';
import { FILE, openEditor, PUMP, pagePoint, pumpStation, row } from './editor';

let site: DevSite;

test.beforeEach(async () => {
  site = await pumpStation();
});

test.afterEach(async () => {
  await site.stop();
});

async function drawnObjects(page: Page, text: string): Promise<{ all: number; bound: number }> {
  return page.evaluate((source) => {
    const root = new DOMParser().parseFromString(source, 'image/svg+xml').documentElement;
    const objects = [...root.children].filter((c) => !['title', 'desc', 'defs', 'style', 'metadata'].includes(c.localName));
    const bound = objects.filter((o) => [o, ...o.querySelectorAll('*')].some((e) => e.getAttributeNames().some((n) => n.startsWith('data-iron-'))));
    return { all: objects.length, bound: bound.length };
  }, text);
}

async function counts(page: Page): Promise<Record<string, number>> {
  const out: Record<string, number> = {};
  for (const name of ['objects', 'bound', 'unbound', 'diagnostics']) out[name] = Number(await page.getByTestId(`page-count-${name}`).textContent());
  return out;
}

test('the inspector is never empty: with nothing selected it shows the page, its size, and counts that match the file', async ({ page }) => {
  await openEditor(page, site);
  const inspector = page.getByTestId('inspector');
  await expect(inspector.getByTestId('inspector-title')).toHaveText('Page');
  await expect(inspector.getByTestId('page-size')).toHaveText('640 × 320');
  await expect(inspector.getByTestId('page-title')).toHaveText('Pump station');
  const expected = await drawnObjects(page, site.read(FILE));
  expect(await counts(page)).toEqual({ objects: expected.all, bound: expected.bound, unbound: expected.all - expected.bound, diagnostics: 0 });
  await row(page, PUMP).click();
  await expect(inspector.getByTestId('inspector-title')).toHaveText('Circle r 30');
  await expect(inspector.getByTestId('page-size')).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(inspector.getByTestId('page-size')).toBeVisible();
});

test('a refused edit raises the diagnostics count of the page and the status bar, and opens the panel', async ({ page }) => {
  await openEditor(page, site);
  await expect(page.getByTestId('diagnostics-summary')).toHaveText('No diagnostics');
  await row(page, PUMP).click();
  await page.getByTestId('bind-control').click();
  await page.getByTestId('picker-search').fill('motor');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('diagnostics-summary')).toHaveText('1 refused edit');
  await expect(page.getByTestId('diagnostics')).toBeVisible();
  await page.getByTestId('inspector').getByRole('button', { name: 'Deselect' }).click();
  expect((await counts(page)).diagnostics).toBe(1);
});

test('the status bar shows the selection and the pointer in page units while it is over the page', async ({ page }) => {
  await openEditor(page, site);
  await expect(page.getByTestId('status-selection')).toHaveText('Nothing selected');
  await expect(page.getByTestId('status-pointer')).toHaveText(/x —\s+y —/);
  const at = await pagePoint(page, 100, 50);
  await page.mouse.move(at.x, at.y);
  await expect.poll(async () => {
    const [x, y] = ((await page.getByTestId('status-pointer').textContent()) ?? '').match(/-?\d+(\.\d+)?/g)?.map(Number) ?? [NaN, NaN];
    return Math.max(Math.abs(x - 100), Math.abs(y - 50));
  }).toBeLessThan(1);
  await page.mouse.move(2, 2);
  await expect(page.getByTestId('status-pointer')).toHaveText(/x —\s+y —/);
  await row(page, PUMP).click();
  await expect(page.getByTestId('status-selection')).toHaveText('Circle r 30 · circle');
  await expect(page.getByTestId('status-zoom')).toHaveText(await page.getByTestId('zoom-readout').innerText());
  await expect(page.getByTestId('status-grid')).toHaveText('Grid 10');
});

test('REQ-VIS-026: the shortcuts popover lists the keys by group, closes on Esc, and returns focus to where it was opened', async ({ page }) => {
  await openEditor(page, site);
  const help = page.getByTestId('help');
  await help.focus();
  await help.press('Enter');
  const popover = page.getByTestId('shortcuts');
  await expect(popover).toBeVisible();
  for (const group of ['Selection', 'Arrange', 'View', 'Edit']) await expect(popover.getByRole('region', { name: group })).toBeVisible();
  for (const keys of ['Ctrl+Z', 'Ctrl+Y', 'Ctrl+G', 'Ctrl+Shift+G', 'F2', 'Shift+1', 'Ctrl+Enter', 'F6, Shift+F6', 'PgUp', 'Shift+F10']) await expect(popover.locator('kbd', { hasText: keys }).first()).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(popover).toBeHidden();
  await expect(help).toBeFocused();

  await page.getByTestId('editor-page').focus();
  await page.keyboard.press('?');
  await expect(popover).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(popover).toBeHidden();
  await expect(page.getByTestId('editor-page')).toBeFocused();
  await expect(page.getByTestId('editor')).toHaveAttribute('data-mode', 'edit');
});

test('REQ-VIS-027: status is never accent-coloured: bound is neutral, a refusal and the diagnostics segment use the fault token', async ({ page }) => {
  await openEditor(page, site);
  await row(page, PUMP).click();
  await page.getByTestId('bind-control').click();
  await page.getByTestId('picker-search').fill('motor');
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('diagnostics-summary')).toHaveText('1 refused edit');
  const colours = await page.evaluate(() => {
    const resolve = (token: string, scope: Element) => {
      const probe = document.createElement('i');
      scope.append(probe);
      probe.style.color = `var(${token})`;
      const colour = getComputedStyle(probe).color;
      probe.remove();
      return colour;
    };
    const editor = document.querySelector('[data-testid="editor"]') as Element;
    const styled = (selector: string) => {
      const element = document.querySelector(selector) as Element;
      const style = getComputedStyle(element);
      return [style.color, style.borderTopColor, style.backgroundColor];
    };
    return {
      accents: ['--accent', '--accent-fill', '--accent-hover', '--accent-active'].map((t) => resolve(t, editor)),
      fault: resolve('--fault', editor),
      bound: styled('[data-testid="bound-badge"] > span'),
      write: styled('[data-testid="write-status"]'),
      summary: styled('[data-testid="diagnostics-summary"]'),
      refused: styled('[data-testid="refused-mark"]'),
      refusedOutline: getComputedStyle(document.querySelector('[data-testid="refused-outline"]') as Element).outlineStyle,
    };
  });
  expect(colours.refusedOutline).toBe('solid');
  expect(colours.accents).not.toContain(colours.fault);
  for (const shown of [colours.bound, colours.write, colours.summary]) for (const colour of shown) expect(colours.accents).not.toContain(colour);
  expect(colours.summary[0]).toBe(colours.fault);
  expect(colours.bound).not.toContain(colours.fault);
});

test('the element tree names elements by id, text, or description, with the kind as a muted tag and the binding as a neutral badge', async ({ page }) => {
  await openEditor(page, site);
  await expect(row(page, [1])).toContainText('Rectangle 120 × 200');
  await expect(row(page, [1])).toContainText('rect');
  await expect(row(page, [3])).toContainText('Tank');
  await expect(row(page, [7])).toContainText('pump_1');
  await expect(row(page, [7])).toContainText('g');
  await expect(row(page, [2]).getByTestId('bound-badge')).toHaveAttribute('title', 'station.tank_level');
  await expect(row(page, [2]).getByTestId('bound-badge')).toHaveText('tank_level');
  await row(page, [7]).getByRole('button', { name: 'Collapse' }).click();
  await expect(row(page, PUMP)).toHaveCount(0);
  await row(page, [7]).getByRole('button', { name: 'Expand' }).click();
  await expect(row(page, PUMP)).toHaveCount(1);
});

test('the left panel keeps the structure and the tags in tabs; the tags tab holds the lists with their search', async ({ page }) => {
  await openEditor(page, site);
  await expect(page.getByTestId('element-tree')).toBeVisible();
  await expect(page.getByTestId('tags-list')).toBeHidden();
  await page.getByRole('tab', { name: 'Tags' }).click();
  await expect(page.getByTestId('tags-list')).toBeVisible();
  await expect(page.getByTestId('element-tree')).toBeHidden();
  await page.getByTestId('browse-commands').click();
  await expect(page.getByTestId('commands-list')).toBeVisible();
});

for (const [width, height] of [[1280, 800], [1600, 900]] as const) {
  test(`the layout holds at ${width} × ${height}: one row for the header and the toolbar, no horizontal scroll, panels of fixed width`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await openEditor(page, site);
    const measure = () =>
      page.evaluate(() => {
        const box = (selector: string) => (document.querySelector(selector) as HTMLElement).getBoundingClientRect();
        const overflow = (selector: string) => {
          const element = document.querySelector(selector) as HTMLElement;
          return element.scrollWidth - element.clientWidth;
        };
        const spread = (selector: string) => {
          const middles = [...(document.querySelector(selector) as HTMLElement).children].map((c) => {
            const r = c.getBoundingClientRect();
            return r.top + r.height / 2;
          });
          return Math.max(...middles) - Math.min(...middles);
        };
        return {
          page: [document.documentElement.scrollWidth, document.documentElement.clientWidth],
          barOverflow: overflow('[data-testid="editor-bar"]'),
          toolbarOverflow: overflow('[data-testid="page-toolbar"]'),
          barSpread: spread('[data-testid="editor-bar"]'),
          toolbarSpread: spread('[data-testid="page-toolbar"]'),
          barHeight: box('[data-testid="editor-bar"]').height,
          toolbarHeight: box('[data-testid="page-toolbar"]').height,
          left: box('[data-testid="left-panel"]').width,
          inspector: box('[data-testid="inspector"]').width,
          stage: [box('[data-testid="editor-page"]').width, box('[data-testid="editor-page"]').height],
        };
      });
    const idle = await measure();
    expect(idle.page[0]).toBeLessThanOrEqual(idle.page[1]);
    expect(idle.barOverflow).toBeLessThanOrEqual(0);
    expect(idle.toolbarOverflow).toBeLessThanOrEqual(0);
    expect(idle.barSpread, 'every control of the header is centred on one row').toBeLessThanOrEqual(2);
    expect(idle.toolbarSpread, 'every control of the toolbar is centred on one row').toBeLessThanOrEqual(2);
    expect(idle.barHeight).toBeLessThanOrEqual(60);
    expect(idle.toolbarHeight).toBeLessThanOrEqual(48);
    expect(idle.left).toBeGreaterThanOrEqual(272);
    expect(idle.left).toBeLessThanOrEqual(304);
    expect(idle.inspector).toBeGreaterThanOrEqual(320);
    expect(idle.inspector).toBeLessThanOrEqual(344);
    await row(page, PUMP).click();
    expect(await measure(), 'selecting an element moves nothing').toEqual(idle);
    await row(page, [7]).click();
    expect(await measure()).toEqual(idle);
  });
}

test('a long page title is cut with an ellipsis inside the inspector and its full text is in the tooltip', async ({ page }) => {
  const long = 'Pump station with a very long descriptive title that cannot fit the inspector panel';
  site.write(FILE, site.read(FILE).replace('<title>Pump station</title>', `<title>${long}</title>`));
  await openEditor(page, site);
  const title = page.getByTestId('page-title');
  await expect(title).toHaveText(long);
  const fit = await title.evaluate((element) => {
    const panel = (element.closest('[data-testid="inspector"]') as HTMLElement).getBoundingClientRect();
    const style = getComputedStyle(element);
    return { inside: element.getBoundingClientRect().right <= panel.right, ellipsis: style.textOverflow === 'ellipsis', clipped: element.scrollWidth > element.clientWidth };
  });
  expect(fit).toEqual({ inside: true, ellipsis: true, clipped: true });
  await title.hover();
  await expect(page.getByRole('tooltip', { name: new RegExp(long) })).toBeVisible();
});
