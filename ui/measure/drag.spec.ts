import { expect, test } from '@playwright/test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { runDev } from '../e2e/devsite';
import { injectMessages } from '../e2e/inject';
import { DRAGGED, plantProject } from './plant';

const STEPS = 240;
const out = process.env.IRON_MEASURE_OUT ?? 'measure-results';
const scanRate = process.env.IRON_MEASURE_SCAN_RATE ?? '100ms';

interface Sample {
  frames: number[];
  release: number;
  answered: number;
  request: number;
}

function percentile(sorted: number[], p: number): number {
  return sorted[Math.min(sorted.length - 1, Math.floor((p / 100) * sorted.length))];
}

const RUNS = [
  { elements: 500, values: 'live' },
  { elements: 2000, values: 'live' },
  { elements: 2000, values: 'withheld' },
] as const;

for (const { elements, values } of RUNS) {
  const load = values === 'live' ? `50 tags updating every ${scanRate}` : 'tag updates withheld from the page';
  test(`drag frame time at ${elements} bound elements in Edit mode, ${load}`, async ({ page, browserName, browser }, info) => {
    test.setTimeout(180_000);
    const site = await runDev(plantProject(elements, scanRate));
    if (values === 'withheld') await injectMessages(page, (message) => (message.type === 'tag' ? null : message));
    try {
      await page.setViewportSize({ width: 1600, height: 1000 });
      await page.goto(`${site.base}/#/edit/plant`);
      await expect(page.getByTestId('editor')).toHaveAttribute('data-phase', 'ready', { timeout: 60_000 });
      const dragged = page.locator(`#${DRAGGED}`);
      await expect(dragged).toHaveClass(/fill-(green-500|gray-400)/, { timeout: 30_000 });
      await dragged.click();
      await expect(page.getByTestId('inspector-address')).toHaveText(`#${DRAGGED}`);
      await page.waitForTimeout(2000);
      const box = await dragged.boundingBox();
      if (!box) throw new Error('the dragged circle is not drawn');
      const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];

      await page.evaluate(() => {
        const state = { frames: [] as number[], release: 0, answered: 0, run: true };
        Object.assign(window, { measured: state });
        const tick = (t: number) => {
          state.frames.push(t);
          if (state.run) requestAnimationFrame(tick);
        };
        requestAnimationFrame(tick);
        addEventListener('pointerup', () => (state.release = performance.now()), { capture: true });
        const status = document.querySelector('[data-testid="write-status"]');
        new MutationObserver(() => {
          if (state.release && !state.answered && status?.getAttribute('data-writing') === 'false') state.answered = performance.now();
        }).observe(status as Element, { attributes: true, childList: true, subtree: true, characterData: true });
      });
      await page.mouse.move(x, y);
      await page.mouse.down();
      for (let i = 1; i <= STEPS; i++) {
        const phase = (i / STEPS) * Math.PI * 2;
        await page.mouse.move(x + Math.sin(phase) * 200, y + (1 - Math.cos(phase)) * 80);
      }
      await page.evaluate(() => ((window as unknown as { measured: { run: boolean } }).measured.run = false));
      await page.mouse.move(x + 37, y + 11);
      await page.mouse.up();
      await expect(page.getByTestId('write-status')).toHaveText('every change written');
      await expect.poll(() => site.read('config/mimics/plant.svg')).toContain('cx="');
      await expect
        .poll(() => page.evaluate(() => (window as unknown as { measured: { answered: number } }).measured.answered))
        .toBeGreaterThan(0);
      const sample = await page.evaluate(() => {
        const state = (window as unknown as { measured: { frames: number[]; release: number; answered: number } }).measured;
        const edits = performance.getEntriesByType('resource').filter((e) => e.name.endsWith('/api/v1/dev/edits'));
        return { frames: state.frames, release: state.release, answered: state.answered, request: edits.at(-1)?.duration ?? -1 };
      });
      const intervals = (sample as Sample).frames.slice(1).map((t, i) => t - sample.frames[i]);
      const sorted = [...intervals].sort((a, b) => a - b);
      const result = {
        elements,
        project: info.project.name,
        browser: `${browserName} ${browser.version()}`,
        frames: intervals.length,
        median_ms: Number(percentile(sorted, 50).toFixed(2)),
        p95_ms: Number(percentile(sorted, 95).toFixed(2)),
        max_ms: Number(sorted[sorted.length - 1].toFixed(2)),
        scan_rate: scanRate,
        values,
        longer_than_one_refresh: intervals.filter((v) => v > 20).length,
        edit_request_ms: Number(sample.request.toFixed(1)),
        release_to_answered_ms: Number((sample.answered - sample.release).toFixed(1)),
      };
      console.log(JSON.stringify(result));
      mkdirSync(out, { recursive: true });
      writeFileSync(`${out}/drag-${info.project.name}-${elements}-${values}-${scanRate}.json`, `${JSON.stringify(result, null, 2)}\n`);
    } finally {
      await site.stop();
    }
  });
}
