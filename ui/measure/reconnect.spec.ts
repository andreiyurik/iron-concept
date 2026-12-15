import { expect, test } from '@playwright/test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { drawn, FILE, openEditor, PUMP, pumpStation } from '../e2e/editor';

const WRITES = 20;
const out = process.env.IRON_MEASURE_OUT ?? 'measure-results';

function summary(values: number[]): { median_ms: number; worst_ms: number } {
  const sorted = [...values].sort((a, b) => a - b);
  return { median_ms: Number(sorted[Math.floor(sorted.length / 2)].toFixed(1)), worst_ms: Number(sorted[sorted.length - 1].toFixed(1)) };
}

test(`the reload after each of ${WRITES} written nudges: answer, socket closed, live again`, async ({ page }, info) => {
  test.skip(info.project.name !== 'chromium-vsync', 'one browser setting is enough for a server-side window');
  test.setTimeout(180_000);
  const site = await pumpStation();
  const answers: number[] = [];
  const closes: number[] = [];
  const lives: number[] = [];
  page.on('response', (r) => r.url().endsWith('/api/v1/dev/edits') && answers.push(Date.now()));
  page.on('websocket', (ws) => {
    ws.on('close', () => closes.push(Date.now()));
    ws.on('framereceived', ({ payload }) => String(payload).includes('"type":"snapshot"') && lives.push(Date.now()));
  });
  try {
    await openEditor(page, site);
    await drawn(page, PUMP).click();
    const connection = page.getByTestId('connection');
    for (let i = 1; i <= WRITES; i++) {
      const generation = Number(/configuration (\d+)/.exec((await connection.textContent()) ?? '')?.[1]);
      await page.keyboard.press('ArrowRight');
      await expect.poll(() => site.read(FILE)).toContain(`cx="${260 + i}"`);
      await expect(connection).toHaveText(new RegExp(`configuration ${generation + 1} live$`), { timeout: 15_000 });
    }
    const closed = answers.map((answered) => (closes.find((t) => t >= answered) ?? NaN) - answered);
    const dead = closes.slice(-WRITES).map((t) => (lives.find((l) => l >= t) ?? NaN) - t);
    const result = {
      writes: answers.length,
      reconnects: closes.length,
      answer_to_socket_closed: summary(closed),
      socket_closed_to_live: summary(dead),
      answer_to_live: summary(answers.map((a, i) => closed[i] + dead[i])),
    };
    console.log(JSON.stringify(result));
    expect(answers).toHaveLength(WRITES);
    mkdirSync(out, { recursive: true });
    writeFileSync(`${out}/reconnect.json`, `${JSON.stringify(result, null, 2)}\n`);
  } finally {
    await site.stop();
  }
});
