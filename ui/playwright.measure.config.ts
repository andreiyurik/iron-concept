import { defineConfig, devices } from '@playwright/test';

const desktop = { ...devices['Desktop Chrome'], viewport: { width: 1600, height: 1000 } };

export default defineConfig({
  testDir: './measure',
  timeout: 180_000,
  workers: 1,
  retries: 0,
  reporter: [['list']],
  projects: [
    { name: 'chromium-vsync', use: desktop },
    { name: 'chromium-uncapped', use: { ...desktop, launchOptions: { args: ['--disable-frame-rate-limit', '--disable-gpu-vsync'] } } },
  ],
});
