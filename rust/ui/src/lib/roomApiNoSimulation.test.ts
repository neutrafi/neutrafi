import { describe, expect, it } from 'vitest'
import { correctionSetEnabled } from './api'
import { resetMockBackend } from './mock'
import { createSurveyEngine } from './roomApi'

describe('survey analysis without recordings', () => {
  it('stops with an error instead of analysing a simulated room', async () => {
    const engine = createSurveyEngine({ persist: false })
    engine.startSurvey()
    await engine.analyze()
    expect(engine.getState().analysis).toBeNull()
    expect(engine.getState().error).toBe('No recordings for this survey. Measure the seat again.')
    engine.dispose()
  })
})

describe('the seat check', () => {
  it('refuses to measure while Correction is off', async () => {
    await correctionSetEnabled(false)
    const engine = createSurveyEngine({ persist: false })
    engine.startSurvey()
    await engine.verify()
    expect(engine.getState().verification).toBeNull()
    expect(engine.getState().error).toMatch(/^Correction is off, so the sweep would measure/)
    engine.dispose()
    resetMockBackend()
  })
})
