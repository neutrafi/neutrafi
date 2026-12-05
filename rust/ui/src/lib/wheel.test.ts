import { describe, expect, it } from 'vitest'
import { PIXELS_PER_STEP, wheelSteps } from './wheel'

describe('wheelSteps', () => {
  it('moves one step per mouse-wheel notch, up raises', () => {
    const state = { rest: 0 }
    expect(wheelSteps({ deltaY: -4, deltaMode: 0, wheelDeltaY: 120 }, state)).toBe(1)
    expect(wheelSteps({ deltaY: 8, deltaMode: 0, wheelDeltaY: -240 }, state)).toBe(-2)
  })

  it('accumulates small trackpad deltas instead of dropping them', () => {
    const state = { rest: 0 }
    const steps = Array.from({ length: PIXELS_PER_STEP * 3 }, () =>
      wheelSteps({ deltaY: -1, deltaMode: 0, wheelDeltaY: 3 }, state),
    )
    expect(steps.reduce((sum, step) => sum + step, 0)).toBe(3)
  })

  it('turns a big flick into proportional steps, not one per event', () => {
    const state = { rest: 0 }
    expect(wheelSteps({ deltaY: 60, deltaMode: 0 }, state)).toBe(-10)
    expect(state.rest).toBe(0)
  })

  it('reads line-mode deltas as 16 px lines', () => {
    expect(wheelSteps({ deltaY: -3, deltaMode: 1 }, { rest: 0 })).toBe(8)
  })
})
