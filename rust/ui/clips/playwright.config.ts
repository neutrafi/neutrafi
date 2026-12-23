import { fileURLToPath } from 'node:url'
import { defineConfig, devices } from '@playwright/test'
import { README_TITLES } from './looks'

const uiDir = fileURLToPath(new URL('..', import.meta.url))

export default defineConfig({
  testDir: '.',
  testMatch: '*.clip.ts',
  workers: 1,
  fullyParallel: false,
  retries: 0,
  // Filming one second takes several seconds.
  timeout: 900_000,
  expect: { timeout: 60_000 },
  reporter: [['list']],
  use: {
    ...devices['Desktop Chrome'],
    baseURL: 'http://127.0.0.1:4174',
    viewport: { width: 1200, height: 750 },
    deviceScaleFactor: 2,
    colorScheme: 'dark',
    reducedMotion: 'no-preference',
  },
  webServer: {
    command: 'npm run dev -- --host 127.0.0.1 --port 4174',
    url: 'http://127.0.0.1:4174',
    reuseExistingServer: true,
    timeout: 120_000,
    cwd: uiDir,
  },
  projects: [
    { name: 'guide' },
    { name: 'readme', testMatch: Object.keys(README_TITLES).map((name) => `${name}.clip.ts`) },
  ],
})
