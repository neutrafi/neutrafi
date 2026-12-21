import { describe, expect, it } from 'vitest'
import { createSurveyEngine } from './roomApi'

describe('survey analysis without recordings', () => {
  it('stops with an error instead of analysing a simulated room', async () => {
    const engine = createSurveyEngine({ persist: false })
    engine.startSurvey()
    await engine.analyze()
    expect(engine.getState().analysis).toBeNull()
    expect(engine.getState().error).toBe(
      'No recordings for this survey. Measure the seat again.',
    )
    engine.dispose()
  })
})
