/**
 * Travel, in CSS pixels, for one step. WebKit on macOS smooths each mouse
 * notch into a stream of small pixel events that adds up to 40 px, with no
 * notch marker, so 40 px keeps one notch at one step there too.
 */
export const PIXELS_PER_STEP = 40

export interface WheelInput {
  deltaY: number
  deltaMode: number
  /** Non-standard but set by WebKit and Chromium: ±120 per mouse-wheel notch. */
  wheelDeltaY?: number
}

/**
 * Whole steps for one wheel event; positive raises the value. A mouse-wheel
 * notch is one step. Trackpad travel accumulates in `state.rest` so slow
 * scrolls still move and a flick does not jump the whole range.
 */
export function wheelSteps(event: WheelInput, state: { rest: number }): number {
  const notch = event.wheelDeltaY ?? 0
  if (notch !== 0 && notch % 120 === 0) {
    state.rest = 0
    return notch / 120
  }
  const pixels =
    event.deltaMode === 1
      ? event.deltaY * 16
      : event.deltaMode === 2
        ? event.deltaY * 100
        : event.deltaY
  state.rest -= pixels
  const steps = Math.trunc(state.rest / PIXELS_PER_STEP)
  state.rest -= steps * PIXELS_PER_STEP
  return steps
}
