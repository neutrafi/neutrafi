import { fileURLToPath } from 'node:url'
import { defineConfig, devices } from '@playwright/test'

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
    {
      name: 'chromium',
      use: {
        ...devices['Desktop Chrome'],
        viewport: { width: 1200, height: 750 },
        deviceScaleFactor: 2,
        colorScheme: 'dark',
        reducedMotion: 'no-preference',
      },
    },
  ],
})
