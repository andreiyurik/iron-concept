import { expect, test } from '@playwright/test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { runDev } from '../e2e/devsite';
import { countFrames, frameStats, stopCounting } from './frames';
import { DRAGGED, plantProject } from './plant';
import { mainThreadWork, traced } from './trace';

const ELEMENTS = 2000;
const WATCHED_MS = 5000;
const out = process.env.IRON_MEASURE_OUT ?? 'measure-results';
const scanRate = process.env.IRON_MEASURE_SCAN_RATE ?? '100ms';

test(`frame time of the operator's mimic screen at ${ELEMENTS} bound elements, 50 tags updating every ${scanRate}`, async ({ page, browserName, browser }, info) => {
  test.setTimeout(180_000);
  const site = await runDev(plantProject(ELEMENTS, scanRate));
  try {
    await page.goto(`${site.base}/#/mimics/plant`);
    await expect(page.getByTestId('mimic').locator(`#${DRAGGED}`)).toHaveClass(/fill-(green-500|gray-400)/, { timeout: 60_000 });
    await page.waitForTimeout(2000);
    const trace = await traced(browser, page, async () => {
      await countFrames(page);
      await page.waitForTimeout(WATCHED_MS);
      await stopCounting(page);
    });
    const stats = await frameStats(page);
    const result = {
      elements: ELEMENTS,
      screen: 'operator mimic',
      project: info.project.name,
      browser: `${browserName} ${browser.version()}`,
      scan_rate: scanRate,
      ...stats,
      ...mainThreadWork(trace, stats.frames),
    };
    console.log(JSON.stringify(result));
    mkdirSync(out, { recursive: true });
    writeFileSync(`${out}/screen-${info.project.name}-${ELEMENTS}-${scanRate}.json`, `${JSON.stringify(result, null, 2)}\n`);
  } finally {
    await site.stop();
  }
});
