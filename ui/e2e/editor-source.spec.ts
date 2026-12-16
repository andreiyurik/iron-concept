import { expect, type Page, test } from '@playwright/test';
import type { DevSite } from './devsite';
import { choose, drawn, FILE, openEditor, PUMP, PUMP_GROUP, pumpStation, settled } from './editor';

const FONTS = {
  narrow: '.mimic text { font-family: serif !important; font-size: 9px !important; font-weight: 400 !important; }',
  wide: '.mimic text { font-family: monospace !important; font-size: 31px !important; font-weight: 900 !important; }',
};

async function gestures(page: Page, site: DevSite, css: string): Promise<{ file: string; measured: number }> {
  await openEditor(page, site);
  await page.addStyleTag({ content: css });
  const measured = await page.evaluate(() => (document.querySelector('[data-testid="editor-page"] .mimic > svg > :nth-child(12)') as unknown as SVGGraphicsElement).getBBox().width);
  await choose(page, PUMP, [11], [12]);
  await page.getByTestId('action-align-top').click();
  await settled(page);
  await page.getByTestId('action-distribute-x').click();
  await settled(page);
  await page.getByTestId('action-align-centre').click();
  await settled(page);
  await choose(page, PUMP_GROUP);
  await page.getByTestId('field-left').fill('300');
  await page.keyboard.press('Enter');
  await settled(page);
  await expect(drawn(page, PUMP_GROUP)).toHaveAttribute('transform', /translate/);
  return { file: site.read(FILE), measured };
}

test('REQ-VIS-031: the same gestures write the same file bytes whatever font the browser draws the text in', async ({ page }) => {
  const narrow = await pumpStation();
  const first = await gestures(page, narrow, FONTS.narrow).finally(() => narrow.stop());
  const wide = await pumpStation();
  const second = await gestures(page, wide, FONTS.wide).finally(() => wide.stop());
  expect(Math.abs(first.measured - second.measured), 'the two fonts really measure differently').toBeGreaterThan(20);
  expect(second.file).toBe(first.file);
  expect(first.file).not.toBe('');
});
