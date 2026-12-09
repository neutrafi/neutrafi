/**
 * Speaker & room measurement: the 11-step state machine plus a mock `SurveyEngine`.
 *
 * The real measurement engine (`nf-room`) lands later. This module owns the
 * product state machine now so the UI, tests and the eventual Tauri bridge can
 * share one contract:
 *
 *   const engine = createMockSurveyEngine()
 *   engine.subscribe(render)
 *   engine.startSurvey()
 *   await engine.checkLevel()
 *
 * The engine is deliberately framework-free. `useSyncExternalStore` adapts it
 * to React; Vitest drives it directly. No audio is produced here and every
 * number below is a deterministic mock of the designed experience.
 */
export * from './types'
export * from './flow'
export * from './storage'
export * from './draft'
export * from './selectors'
export * from './curves'
export * from './reducer'
export * from './engine'
export { cloneDraft as cloneSurveyDraft } from './reducer'
export type { MeasureInputDevice } from '@/lib/measureApi'
