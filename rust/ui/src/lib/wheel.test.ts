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
    expect(wheelSteps({ deltaY: 400, deltaMode: 0 }, state)).toBe(-10)
    expect(state.rest).toBe(0)
  })

  it('moves one step for a WebKit macOS notch, which arrives as a smoothed 40 px stream', () => {
    // Measured in WKWebView: one synthetic line tick, deltaY values, wheelDeltaY = -3 × deltaY.
    const stream = [7, 13, 8, 5, 3, 2, 1, 1]
    const state = { rest: 0 }
    const steps = stream.map((deltaY) =>
      wheelSteps({ deltaY: -deltaY, deltaMode: 0, wheelDeltaY: 3 * deltaY }, state),
    )
    expect(steps.reduce((sum, step) => sum + step, 0)).toBe(1)
  })

  it('reads line-mode deltas as 16 px lines', () => {
    expect(wheelSteps({ deltaY: -5, deltaMode: 1 }, { rest: 0 })).toBe(2)
  })
})
