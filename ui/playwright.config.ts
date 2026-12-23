import { defineConfig, devices } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const binary = resolve(process.env.IRON_BIN ?? '../target/debug/iron');

if (!process.env.IRON_E2E_ROOT) {
  const root = mkdtempSync(join(tmpdir(), 'iron-e2e-'));
  execFileSync(binary, ['new', join(root, 'greenhouse'), '--template', 'greenhouse'], { stdio: 'inherit' });
  mkdirSync(join(root, 'greenhouse/config/mimics'));
  copyFileSync(resolve('e2e/fixtures/overview.svg'), join(root, 'greenhouse/config/mimics/overview.svg'));
  process.env.IRON_E2E_ROOT = root;
  process.env.IRON_E2E_PORT ??= String(20000 + Math.floor(Math.random() * 8000));
}

const root = process.env.IRON_E2E_ROOT;
const port = process.env.IRON_E2E_PORT;
const base = `http://127.0.0.1:${port}`;

export function ironServer(generators: string[]) {
  return {
    command: [
      `"${binary}" server --role all`,
      `--project "${join(root, 'greenhouse')}"`,
      `--data-dir "${join(root, 'data')}"`,
      `--listen 127.0.0.1:${port}`,
      '--sim',
      ...generators.map((g) => `--set ${g}`),
    ].join(' '),
    url: `${base}/api/v1/health`,
    timeout: 60_000,
    reuseExistingServer: false,
    stdout: 'pipe' as const,
    stderr: 'pipe' as const,
  };
}

export default defineConfig({
  testDir: './e2e',
  timeout: 90_000,
  workers: 1,
  retries: 0,
  reporter: [['list']],
  use: { baseURL: base, trace: 'retain-on-failure' },
  projects: [
    { name: 'chromium', use: { ...devices['Desktop Chrome'], viewport: { width: 1400, height: 1000 } } },
    { name: 'firefox', testMatch: /(editor-(bindings-)?keys|mimic-fault)\.spec\.ts/, use: { ...devices['Desktop Firefox'], viewport: { width: 1400, height: 1000 } } },
  ],
  webServer: ironServer([
    'zone_1.air_temperature=sine:30:42:60s',
    'zone_1.humidity=walk:70:2:40:95',
    'site.outdoor_temperature=sine:-5:15:120s',
    'site.irrigation_pump_running=cycle:10s:false:true',
  ]),
});
