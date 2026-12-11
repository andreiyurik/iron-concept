import { expect, type Locator, test } from '@playwright/test';
import { type ChildProcess, execFileSync, spawn } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { arch, cpus, platform, tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const binary = resolve(process.env.IRON_BIN ?? '../target/debug/iron');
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

async function healthy(base: string, child: ChildProcess, log: () => string): Promise<void> {
  const deadline = Date.now() + 60_000;
  while (Date.now() < deadline) {
    if (child.exitCode !== null) throw new Error(`iron dev exited with ${child.exitCode}:\n${log()}`);
    try {
      if ((await fetch(`${base}/api/v1/health`)).ok) return;
    } catch {
      await new Promise((r) => setTimeout(r, 50));
    }
  }
  throw new Error(`iron dev did not answer within 60 s:\n${log()}`);
}

test('REQ-CLI-007 to REQ-CLI-010: iron new, then iron dev — a live dashboard, a live edit, a diagnostic, a fix', async ({
  page,
}) => {
  mkdirSync(artifacts, { recursive: true });
  const project = join(mkdtempSync(join(tmpdir(), 'iron-dev-e2e-')), 'greenhouse');
  const port = 49000 + Math.floor(Math.random() * 1000);
  const base = `http://127.0.0.1:${port}`;
  const zone = join(project, 'config/tags/zone_1.yaml');

  const began = performance.now();
  execFileSync(binary, ['new', project, '--template', 'greenhouse'], { stdio: 'inherit' });
  const dev = spawn(binary, ['dev', '--project', project, '--port', String(port)], { stdio: ['ignore', 'pipe', 'pipe'] });
  let output = '';
  dev.stdout?.on('data', (chunk) => (output += String(chunk)));
  dev.stderr?.on('data', (chunk) => (output += String(chunk)));

  try {
    await healthy(base, dev, () => output);
    await page.goto(`${base}/`);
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
    const labelled = original.replace(/^  air_temperature:\n/m, `  air_temperature:\n    description: "${label}"\n`);
    expect(labelled).not.toBe(original);

    await test.step('a saved valid edit appears without a restart', async () => {
      writeFileSync(zone, labelled);
      await expect(page.getByText(label)).toBeVisible({ timeout: 15_000 });
      await expect(page.getByTestId('dev-generation')).toHaveText('dev · configuration 2');
      await expect(page.getByTestId('connection')).toContainText('live');
      await expect(value).not.toHaveText('—');
      expect(dev.exitCode).toBeNull();
    });

    await test.step('REQ-VIS-005: a saved broken file shows its diagnostic in the overlay; the site keeps running', async () => {
      writeFileSync(zone, labelled.replace('limit: 38', 'limit: 99'));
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

    await test.step('REQ-VIS-005: scrolled down, the overlay sits below the header and never covers the connection state', async () => {
      await page.evaluate(() => window.scrollTo(0, document.body.scrollHeight));
      expect(await page.evaluate(() => window.scrollY)).toBeGreaterThan(0);
      const header = await box(page.getByRole('banner'));
      const overlay = await box(page.getByTestId('dev-overlay'));
      expect(header.y).toBe(0);
      expect(overlay.y).toBeGreaterThanOrEqual(header.y + header.height - 1);
      await expect(page.getByTestId('connection')).toBeVisible();
      await page.evaluate(() => window.scrollTo(0, 0));
    });

    await test.step('REQ-VIS-005: fixing the file clears the overlay', async () => {
      writeFileSync(zone, labelled);
      await expect(page.getByTestId('dev-overlay')).toHaveCount(0, { timeout: 15_000 });
      await expect(page.getByTestId('connection')).toContainText('live');
      expect(dev.exitCode).toBeNull();
      await page.screenshot({ path: `${artifacts}/dev.png`, fullPage: true });
    });
  } finally {
    dev.kill('SIGINT');
    await new Promise((r) => (dev.exitCode !== null ? r(null) : dev.once('exit', r)));
  }
});
