import { expect, type Locator, test } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { arch, cpus, platform, tmpdir } from 'node:os';
import { join } from 'node:path';
import { binary, runDev } from './devsite';

const artifacts = process.env.IRON_E2E_ARTIFACTS ?? 'e2e-artifacts';
const environment =
  process.env.IRON_E2E_ENVIRONMENT ?? `${platform()} ${arch()}, ${cpus().length} CPUs, binary ${binary}`;
const temperature = 'zone_1.air_temperature';
const label = 'Tomato house air, edited live';

async function box(locator: Locator): Promise<{ x: number; y: number; width: number; height: number }> {
  const found = await locator.boundingBox();
  if (!found) throw new Error(`${String(locator)} is not rendered`);
  return found;
}

test('REQ-CLI-007 to REQ-CLI-010: iron new, then iron dev — a live dashboard, a live edit, a diagnostic, a fix', async ({
  page,
}) => {
  mkdirSync(artifacts, { recursive: true });
  const project = join(mkdtempSync(join(tmpdir(), 'iron-dev-e2e-')), 'greenhouse');
  const zone = join(project, 'config/tags/zone_1.yaml');

  const began = performance.now();
  execFileSync(binary, ['new', project, '--template', 'greenhouse'], { stdio: 'inherit' });
  const dev = await runDev(project);

  try {
    await page.goto(`${dev.base}/#/area/zone_1`);
    const value = page.getByTestId(`value-${temperature}`);

    await test.step('the dashboard shows a live simulated value; the wall time from iron new is measured', async () => {
      await expect(value).not.toHaveText('—', { timeout: 30_000 });
      const seconds = ((performance.now() - began) / 1000).toFixed(1);
      const line = `measured: iron new → first live value in the browser: ${seconds} s (${environment})`;
      console.log(line);
      writeFileSync(`${artifacts}/time-to-first-value.txt`, `${line}\n`);
      await expect(page.getByTestId('connection')).toContainText('live');
      await expect(page.getByTestId('dev-generation')).toHaveText('dev · configuration 1');
    });

    await test.step('every greenhouse tag has a simulation, and values change', async () => {
      await expect(page.getByText('UNKNOWN', { exact: true })).toHaveCount(0, { timeout: 30_000 });
      const first = await value.textContent();
      await expect(value).not.toHaveText(first ?? '', { timeout: 30_000 });
    });

    const original = readFileSync(zone, 'utf8');
    const labelled = original.replace(/^      air_temperature:\n/m, `      air_temperature:\n        description: "${label}"\n`);
    expect(labelled).not.toBe(original);

    await test.step('a saved valid edit appears without a restart', async () => {
      writeFileSync(zone, labelled);
      await expect(page.getByText(label)).toBeVisible({ timeout: 15_000 });
      await expect(page.getByTestId('dev-generation')).toHaveText('dev · configuration 2');
      await expect(page.getByTestId('connection')).toContainText('live');
      await expect(value).not.toHaveText('—');
      expect(dev.running()).toBe(true);
    });

    await test.step('REQ-VIS-005: a saved broken file shows its diagnostic in the overlay; the site keeps running', async () => {
      writeFileSync(zone, labelled.replace('limit: 1500', 'limit: 9900'));
      const overlay = page.getByTestId('dev-overlay');
      await expect(overlay).toBeVisible({ timeout: 15_000 });
      const diagnostic = overlay.getByTestId('diagnostic-IRON-E042');
      await expect(diagnostic).toBeVisible();
      await expect(diagnostic.getByTestId('diagnostic-location')).toHaveText(/^config\/tags\/zone_1\.yaml:\d+:\d+$/);
      await expect(diagnostic).toContainText('hint:');
      await expect(page.getByText(label)).toBeVisible();
      await expect(page.getByTestId('dev-generation')).toHaveText('dev · configuration 2');
      await page.screenshot({ path: `${artifacts}/dev-overlay.png`, fullPage: true });
    });

    await test.step('REQ-VIS-005: the overlay sits below the header and the alarm banner and never covers the connection state', async () => {
      const header = await box(page.getByRole('banner'));
      const banner = await box(page.getByTestId('alarm-banner'));
      const overlay = await box(page.getByTestId('dev-overlay'));
      expect(header.y).toBe(0);
      expect(overlay.y).toBeGreaterThanOrEqual(banner.y + banner.height - 1);
      await expect(page.getByTestId('connection')).toBeVisible();
    });

    await test.step('REQ-VIS-005: fixing the file clears the overlay', async () => {
      writeFileSync(zone, labelled);
      await expect(page.getByTestId('dev-overlay')).toHaveCount(0, { timeout: 15_000 });
      await expect(page.getByTestId('connection')).toContainText('live');
      expect(dev.running()).toBe(true);
      await page.screenshot({ path: `${artifacts}/dev.png`, fullPage: true });
    });
  } finally {
    await dev.stop();
  }
});
