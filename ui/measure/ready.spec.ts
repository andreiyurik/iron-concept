import { expect, type Page, test } from '@playwright/test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { runDev } from '../e2e/devsite';
import { drawn, FILE, openEditor, PUMP, pumpStation } from '../e2e/editor';
import { DRAGGED, plantProject } from './plant';

const WRITES = 20;
const out = process.env.IRON_MEASURE_OUT ?? 'measure-results';
const scanRate = process.env.IRON_MEASURE_SCAN_RATE ?? '100ms';

interface Marks {
  pressed: number[];
  ready: number[];
}

interface Run {
  name: string;
  file: string;
  from: number;
  open: (page: Page) => Promise<{ base: string; read: (file: string) => string; stop: () => Promise<void> }>;
}

const RUNS: Run[] = [
  {
    name: 'pump-station',
    file: FILE,
    from: 260,
    open: async (page) => {
      const site = await pumpStation();
      await openEditor(page, site);
      await drawn(page, PUMP).click();
      return site;
    },
  },
  {
    name: '500-elements',
    file: 'config/mimics/plant.svg',
    from: 800,
    open: async (page) => {
      const site = await runDev(plantProject(500, scanRate));
      await page.goto(`${site.base}/#/edit/plant`);
      await expect(page.getByTestId('editor')).toHaveAttribute('data-phase', 'ready', { timeout: 60_000 });
      await page.locator(`#${DRAGGED}`).click();
      await expect(page.getByTestId('inspector-address')).toHaveText(`#${DRAGGED}`);
      return site;
    },
  },
];

function summary(values: number[]): { median_ms: number; worst_ms: number } {
  const sorted = [...values].sort((a, b) => a - b);
  return { median_ms: Number(sorted[Math.floor(sorted.length / 2)].toFixed(1)), worst_ms: Number(sorted[sorted.length - 1].toFixed(1)) };
}

for (const run of RUNS) {
  test(`${run.name}: from each of ${WRITES} nudges to the editor ready for the next one`, async ({ page }, info) => {
    test.skip(info.project.name !== 'chromium-vsync', 'one browser setting is enough for a server round trip');
    test.setTimeout(180_000);
    let closes = 0;
    page.on('websocket', (ws) => ws.on('close', () => closes++));
    await page.setViewportSize({ width: 1600, height: 1000 });
    const site = await run.open(page);
    try {
      await page.evaluate(() => {
        const marks: Marks = { pressed: [], ready: [] };
        const status = document.querySelector('[data-testid="write-status"]') as Element;
        window.addEventListener('keydown', () => marks.pressed.push(performance.now()), true);
        new MutationObserver(() => status.textContent === 'every change written' && marks.ready.push(performance.now())).observe(status, {
          childList: true,
          subtree: true,
          characterData: true,
        });
        Object.assign(window, { marks });
      });
      for (let i = 1; i <= WRITES; i++) {
        await page.keyboard.press('ArrowRight');
        await expect.poll(() => site.read(run.file)).toContain(`cx="${run.from + i}"`);
        await expect(page.getByTestId('write-status')).toHaveText('every change written');
      }
      const { pressed, ready } = await page.evaluate(() => (window as unknown as { marks: Marks }).marks);
      const answered = await page.evaluate(() =>
        performance
          .getEntriesByType('resource')
          .filter((e) => e.name.endsWith('/api/v1/dev/edits'))
          .map((e) => (e as PerformanceResourceTiming).responseEnd),
      );
      const after = (from: number[], to: number[]) => from.map((t) => (to.find((u) => u >= t) ?? NaN) - t);
      const result = {
        mimic: run.name,
        writes: answered.length,
        reconnects: closes,
        pressed_to_answered: summary(after(pressed, answered)),
        pressed_to_ready: summary(after(pressed, ready)),
      };
      console.log(JSON.stringify(result));
      expect(answered).toHaveLength(WRITES);
      expect(closes).toBe(0);
      mkdirSync(out, { recursive: true });
      writeFileSync(`${out}/ready-${run.name}.json`, `${JSON.stringify(result, null, 2)}\n`);
    } finally {
      await site.stop();
    }
  });
}
