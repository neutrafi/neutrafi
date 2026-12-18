import { fileURLToPath, URL } from 'node:url'
import { defineConfig } from 'vitest/config'
import react from '@vitejs/plugin-react'

export default defineConfig({
  // One config for all files: the phone app's own extends a package that only its install has.
  tsconfig: './tsconfig.json',
  plugins: [react()],
  resolve: {
    alias: {
      '@': fileURLToPath(new URL('./src', import.meta.url)),
    },
  },
  test: {
    // jsdom + userEvent flows need more than the 5 s default on loaded CI
    // machines; the suite is I/O- and transform-bound, not CPU-bound.
    testTimeout: 15_000,
    hookTimeout: 15_000,
    environment: 'jsdom',
    globals: true,
    setupFiles: ['./src/test/setup.ts'],
    include: ['src/**/*.test.{ts,tsx}'],
    css: false,
    // 25 jsdom environments on a 10-core machine starve the UI-heavy tests;
    // four workers keeps the full suite both fast and deterministic.
    maxWorkers: 4,
    coverage: {
      // Line coverage is gated by the ratchet in coverage-floors.json.
      provider: 'v8',
      include: ['src/**/*.{ts,tsx}'],
      exclude: ['src/test/**'],
      reporter: ['text-summary', 'json-summary', 'lcov'],
      reportsDirectory: './coverage',
    },
  },
})
