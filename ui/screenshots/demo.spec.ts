import { expect, type Page, test } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { copyExample, runDev } from '../e2e/devsite';
import { centre, pagePoint, settled } from '../e2e/editor';
import { demoStation } from '../e2e/symbols';

const out = resolve(process.env.IRON_SCREENSHOTS ?? '../docs/assets/screenshots');
const viewport = { width: 1280, height: 760 };
const stepMs = 40;
const standbyPumpAt = { x: 660, y: 370 };

const stationSimulation = [
  'pump_1.running=step:true:true:0s',
  'pump_1.motor_current=walk:18:0.4:15:21',
  'station.tank_level=sine:48:66:70s',
  'station.discharge_pressure=walk:5.3:0.15:4.6:6',
  'station.flow=walk:120:2.5:104:134',
];

const POINTER = `
  const pointer = document.createElement('div');
  pointer.style.cssText = 'position:fixed;left:0;top:0;width:22px;height:22px;z-index:2147483647;pointer-events:none;transform:translate(-100px,-100px)';
  pointer.innerHTML = '<svg viewBox="0 0 22 22" width="22" height="22"><path d="M3 2l14 8.5-6.2 1.3L14.5 19l-2.6 1.2-3.6-7.1L4 17.5z" fill="#161616" stroke="#ffffff" stroke-width="1.4" stroke-linejoin="round"/></svg>';
  const follow = (e) => { pointer.style.transform = 'translate(' + (e.clientX - 3) + 'px,' + (e.clientY - 2) + 'px)'; };
  addEventListener('mousemove', follow, true);
  addEventListener('DOMContentLoaded', () => document.body.appendChild(pointer));
`;

class Recording {
  private frames: { file: string; ms: number }[] = [];
  private at = { x: 640, y: 380 };
  constructor(private page: Page, private dir: string) {}

  async frame(ms: number): Promise<void> {
    const file = join(this.dir, `${String(this.frames.length).padStart(4, '0')}.png`);
    await this.page.screenshot({ path: file });
    this.frames.push({ file, ms });
  }

  async hold(ms: number): Promise<void> {
    for (let left = ms; left > 0; left -= 500) {
      await this.page.waitForTimeout(Math.min(500, left));
      await this.frame(Math.min(500, left));
    }
  }

  async glide(to: { x: number; y: number }, steps = 14): Promise<void> {
    const from = this.at;
    for (let i = 1; i <= steps; i += 1) {
      const t = i / steps;
      const eased = t * t * (3 - 2 * t);
      await this.page.mouse.move(from.x + (to.x - from.x) * eased, from.y + (to.y - from.y) * eased);
      await this.frame(stepMs);
    }
    this.at = to;
  }

  write(gif: string): void {
    const list = join(this.dir, 'frames.txt');
    const last = this.frames[this.frames.length - 1];
    writeFileSync(list, [...this.frames.map((f) => `file '${f.file}'\nduration ${(f.ms / 1000).toFixed(3)}`), `file '${last.file}'`].join('\n'));
    execFileSync('ffmpeg', ['-y', '-loglevel', 'error', '-f', 'concat', '-safe', '0', '-i', list, '-vf', 'split[a][b];[a]palettegen=max_colors=96:stats_mode=diff[p];[b][p]paletteuse=dither=none:diff_mode=rectangle', '-fps_mode', 'vfr', gif]);
  }
}

for (const [scheme, suffix] of [['light', ''], ['dark', '-dark']] as const) {
  test(`a symbol placed, moved and bound in the editor, then the change as text, recorded as a GIF, ${scheme}`, async ({ page }) => {
    test.skip(process.env.IRON_DEMO_GIF !== '1', 'recorded on request: needs ffmpeg');
    test.setTimeout(90_000);
    mkdirSync(out, { recursive: true });
    const project = copyExample('pump_station');
    writeFileSync(join(project, 'config/mimics/pump_station.svg'), demoStation());
    const site = await runDev(project, stationSimulation.flatMap((g) => ['--set', g]));
    try {
      await page.addInitScript(POINTER);
      await page.emulateMedia({ colorScheme: scheme });
      await page.setViewportSize(viewport);
      await page.goto(`${site.base}/#/edit/pump_station`);
      await expect(page.getByTestId('editor')).toHaveAttribute('data-phase', 'ready', { timeout: 20_000 });
      await settled(page);
      await page.getByRole('tab', { name: 'Objects' }).click();
      await page.waitForTimeout(6000);
      const film = new Recording(page, mkdtempSync(join(tmpdir(), 'iron-demo-')));
      await page.mouse.move(640, 380);
      await film.hold(1000);

      const tile = page.getByTestId('symbol-pump-centrifugal');
      await tile.scrollIntoViewIfNeeded();
      await film.glide(await centre(tile));
      await film.hold(300);
      await tile.dblclick();
      await settled(page);
      await film.hold(900);

      const placed = page.locator('[data-testid="editor-page"] .mimic svg #pump_centrifugal_1');
      const outline = await placed.locator('circle').first().boundingBox();
      if (!outline) throw new Error('the placed pump has no outline');
      const grip = { x: outline.x + 1, y: outline.y + outline.height / 2 };
      const target = await pagePoint(page, standbyPumpAt.x, standbyPumpAt.y);
      await film.glide(grip);
      await page.mouse.down();
      await film.glide({ x: target.x - outline.width / 2 + 1, y: target.y }, 22);
      await page.mouse.up();
      await settled(page);
      await film.hold(700);

      const slot = page.getByTestId('slot-state');
      await film.glide(await centre(slot));
      await slot.click();
      await film.hold(500);
      for (const key of 'running') {
        await page.keyboard.type(key);
        await film.frame(90);
      }
      await film.hold(500);
      await page.keyboard.press('Enter');
      await settled(page);
      await film.hold(1200);

      const changes = page.getByTestId('changes-toggle');
      await film.glide(await centre(changes));
      await changes.click();
      await film.hold(3500);
      film.write(join(out, `readme-demo${suffix}.gif`));
    } finally {
      await site.stop();
    }
  });
}
