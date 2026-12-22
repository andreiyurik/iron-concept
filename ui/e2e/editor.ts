import { expect, type Locator, type Page } from '@playwright/test';
import { copyExample, type DevSite, runDev } from './devsite';

export const FILE = 'config/mimics/pump_station.svg';
export const PUMP = [7, 0];
export const PUMP_GROUP = [7];
export const RUN_BUTTON = [13];

export interface SentEdit {
  dry_run?: boolean;
  edits: { op: string; file: string; element: string | number[]; attribute?: string; value?: string }[];
}

export interface Traffic {
  edits: SentEdit[];
  commands: string[];
  writes: () => SentEdit[];
}

export function record(page: Page): Traffic {
  const traffic: Traffic = { edits: [], commands: [], writes: () => traffic.edits.filter((e) => e.dry_run !== true) };
  page.on('request', (r) => {
    if (r.method() !== 'POST') return;
    if (r.url().endsWith('/api/v1/dev/edits')) traffic.edits.push(JSON.parse(r.postData() ?? '{}') as SentEdit);
    if (r.url().endsWith('/api/v1/commands')) traffic.commands.push(r.postData() ?? '');
  });
  return traffic;
}

export async function pumpStation(): Promise<DevSite> {
  return runDev(copyExample('pump_station'));
}

export async function openEditor(page: Page, site: DevSite): Promise<void> {
  await page.goto(`${site.base}/#/edit/pump_station`);
  await expect(page.getByTestId('editor')).toHaveAttribute('data-phase', 'ready', { timeout: 20_000 });
  await expect(page.getByTestId('write-status')).toHaveText('All changes written');
  await expect(drawn(page, [12])).toHaveText(/^\d+\.\d m³\/h$/, { timeout: 20_000 });
}

export function drawn(page: Page, path: number[]): Locator {
  return page.locator(`[data-testid="editor-page"] .mimic > svg${path.map((i) => ` > :nth-child(${i + 1})`).join('')}`);
}

export function row(page: Page, path: number[]): Locator {
  return page.getByTestId('element-tree').locator(`[data-path="${path.join('/')}"]`);
}

export function changedLines(before: string, after: string): { line: number; before: string; after: string }[] {
  const a = before.split('\n');
  const b = after.split('\n');
  expect(b.length, 'a gesture changes lines, it never adds or removes one').toBe(a.length);
  return a.flatMap((text, i) => (text === b[i] ? [] : [{ line: i + 1, before: text, after: b[i] }]));
}

export async function written(page: Page, site: DevSite, from: string): Promise<string> {
  await expect.poll(() => site.read(FILE), { timeout: 10_000 }).not.toBe(from);
  await expect(page.getByTestId('write-status')).toHaveText('All changes written');
  return site.read(FILE);
}

export async function centre(locator: Locator): Promise<{ x: number; y: number }> {
  const box = await locator.boundingBox();
  if (!box) throw new Error(`${String(locator)} is not rendered`);
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

export async function watchConnection(page: Page): Promise<void> {
  await page.evaluate(() => {
    const seen: string[] = [];
    const shown = document.querySelector('[data-testid="connection"]') as Element;
    Object.assign(window, { connectionTexts: seen });
    new MutationObserver(() => seen.push(shown.textContent ?? '')).observe(shown, { childList: true, subtree: true, characterData: true });
  });
}

export async function connectionTexts(page: Page): Promise<string[]> {
  return page.evaluate(() => (window as unknown as { connectionTexts: string[] }).connectionTexts);
}

export async function pagePoint(page: Page, x: number, y: number): Promise<{ x: number; y: number }> {
  const sheet = await page.getByTestId('editor-sheet').boundingBox();
  const scale = Number(await page.getByTestId('editor-page').getAttribute('data-zoom'));
  if (!sheet) throw new Error('the page is not drawn');
  return { x: sheet.x + x * scale, y: sheet.y + y * scale };
}

export async function choose(page: Page, ...paths: number[][]): Promise<void> {
  if (!(await page.getByTestId('element-tree').isVisible())) await showStructure(page);
  for (const [i, path] of paths.entries()) await row(page, path).click(i === 0 ? {} : { modifiers: ['Shift'] });
  await expect(page.getByTestId('status-selection')).toHaveAttribute('data-count', String(paths.length));
}

export async function showTags(page: Page): Promise<void> {
  await page.getByRole('tab', { name: 'Tags' }).click();
  await expect(page.getByTestId('tags-list')).toBeVisible();
}

export async function showStructure(page: Page): Promise<void> {
  await page.getByRole('tab', { name: 'Structure' }).click();
  await expect(page.getByTestId('element-tree')).toBeVisible();
}

export async function arrange(page: Page, menu: 'align' | 'order', item: string, keyboard = false): Promise<void> {
  const trigger = page.getByTestId(`${menu}-menu`);
  const entry = page.getByRole('menuitem', { name: item });
  if (keyboard) {
    await trigger.focus();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('menu')).toBeVisible();
    for (let step = 0; step < 12 && !(await entry.evaluate((node) => node === document.activeElement)); step++) await page.keyboard.press('ArrowDown');
    await expect(entry).toBeFocused();
    await page.keyboard.press('Enter');
    return;
  }
  await trigger.click();
  await entry.click();
}

export async function settled(page: Page): Promise<void> {
  await expect(page.getByTestId('write-status')).toHaveText('All changes written');
}

export async function undoAll(page: Page, site: DevSite, original: string): Promise<void> {
  while (await page.getByTestId('undo').isEnabled()) {
    await page.getByTestId('undo').click();
    await settled(page);
  }
  expect(site.read(FILE)).toBe(original);
  await expect(page.getByText('not as the editor planned it'), 'the guard never fires on an exact undo').toHaveCount(0);
}

export async function address(page: Page): Promise<Locator> {
  const heading = page.getByTestId('inspector').getByRole('button', { name: 'Advanced' });
  if ((await heading.getAttribute('aria-expanded')) !== 'true') await heading.evaluate((button) => (button as HTMLElement).click());
  return page.getByTestId('inspector-address');
}
