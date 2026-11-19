import { fileURLToPath, URL } from 'node:url'
import { defineConfig } from 'vitest/config'
import react from '@vitejs/plugin-react'

export default defineConfig({
  plugins: [react()],
  resolve: {
    alias: {
      '@': fileURLToPath(new URL('./src', import.meta.url)),
    },
  },
  test: {
    environment: 'jsdom',
    globals: true,
    setupFiles: ['./src/test/setup.ts'],
    include: ['src/**/*.test.{ts,tsx}'],
    css: false,
    // The pairing/QR tests drive userEvent through several animated sheets and
    // sit just under the 5 s default when every jsdom file runs in parallel.
    testTimeout: 15_000,
    // 25 jsdom environments on a 10-core machine starve the UI-heavy tests;
    // four workers keeps the full suite both fast and deterministic.
    maxWorkers: 4,
  },
})
