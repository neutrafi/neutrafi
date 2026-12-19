import {
  bypassActivate,
  bypassPressIn,
  bypassPressOut,
  initialBypassGesture,
  LATCH_MS,
} from '../bypassLatch'

describe('hold to bypass', () => {
  test('a short hold sends hold then release', () => {
    const down = bypassPressIn(initialBypassGesture, 1_000)
    expect(down.send).toBe('hold')
    const up = bypassPressOut(down.state, 1_000 + LATCH_MS)
    expect(up.send).toBe('release')
    expect(up.state.latched).toBe(false)
  })

  test('a hold longer than 600 ms latches: release is not sent, the next tap releases', () => {
    const down = bypassPressIn(initialBypassGesture, 0)
    const up = bypassPressOut(down.state, LATCH_MS + 1)
    expect(up.send).toBeNull()
    expect(up.state.latched).toBe(true)

    const tap = bypassPressIn(up.state, 5_000)
    expect(tap.send).toBe('release')
    expect(tap.state.latched).toBe(false)
    expect(bypassPressOut(tap.state, 5_050).send).toBeNull()
  })

  test('a release with no press down sends nothing', () => {
    expect(bypassPressOut(initialBypassGesture, 10).send).toBeNull()
  })

  test('screen-reader activate latches, then the next activate releases', () => {
    const first = bypassActivate(initialBypassGesture)
    expect(first.send).toBe('hold')
    expect(first.state.latched).toBe(true)
    const second = bypassActivate(first.state)
    expect(second.send).toBe('release')
    expect(second.state.latched).toBe(false)
  })
})
