import { defineConfig, devices } from '@playwright/test';
import { BASE_URL } from './config';

export default defineConfig({
  testDir: './tests',
  globalSetup: './global-setup.ts',
  // One server and database for the run; the tests are few and quick.
  workers: 1,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? [['list'], ['html', { open: 'never' }]] : 'list',
  timeout: 30_000,
  use: {
    baseURL: BASE_URL,
    trace: 'off',
    screenshot: 'only-on-failure',
  },
  projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }],
});
