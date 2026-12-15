import type { Page } from '@playwright/test';

export interface FrameStats {
  frames: number;
  median_ms: number;
  p95_ms: number;
  max_ms: number;
  longer_than_one_refresh: number;
}

function percentile(sorted: number[], p: number): number {
  return sorted[Math.min(sorted.length - 1, Math.floor((p / 100) * sorted.length))];
}

const rounded = (ms: number) => Number(ms.toFixed(2));

export async function countFrames(page: Page): Promise<void> {
  await page.evaluate(() => {
    const state = { frames: [] as number[], run: true };
    Object.assign(window, { counted: state });
    const tick = (t: number) => {
      state.frames.push(t);
      if (state.run) requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
}

export async function stopCounting(page: Page): Promise<void> {
  await page.evaluate(() => ((window as unknown as { counted: { run: boolean } }).counted.run = false));
}

export async function frameStats(page: Page): Promise<FrameStats> {
  const frames = await page.evaluate(() => (window as unknown as { counted: { frames: number[] } }).counted.frames);
  const intervals = frames.slice(1).map((t, i) => t - frames[i]);
  const sorted = [...intervals].sort((a, b) => a - b);
  return {
    frames: intervals.length,
    median_ms: rounded(percentile(sorted, 50)),
    p95_ms: rounded(percentile(sorted, 95)),
    max_ms: rounded(sorted[sorted.length - 1]),
    longer_than_one_refresh: intervals.filter((v) => v > 20).length,
  };
}
