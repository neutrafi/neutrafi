import { renderHook, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import * as trackingApi from '@/lib/trackingApi'
import { applyTrackingNotice, useLiveTrackingSession } from './useLiveTracking'

const idle = {
  running: true,
  held: [false, false] as [boolean, boolean],
  grille: null,
  grilleFailed: false,
  position: null,
  lastMoveM: null,
  ended: null,
  error: null,
}

describe('applyTrackingNotice', () => {
  it('walks holds, grille and positions', () => {
    let state = applyTrackingNotice(idle, { kind: 'held', speaker: 0 })
    state = applyTrackingNotice(state, { kind: 'held', speaker: 1 })
    expect(state.held).toEqual([true, true])
    state = applyTrackingNotice(state, { kind: 'grille', spacingM: 2, swapped: false })
    expect(state.grille).toEqual({ spacingM: 2, swapped: false })
    state = applyTrackingNotice(state, {
      kind: 'position',
      rangesM: [2.1, 2.2],
      dot: { xM: 1, yM: 1.8, uncertaintyM: 0.02, tracking: 'ok' },
      still: true,
    })
    expect(state.position?.still).toBe(true)
    expect(state.position?.dot?.xM).toBe(1)
  })

  it('keeps what was found when the grille fails and records why locating ended', () => {
    let state = applyTrackingNotice(idle, { kind: 'held', speaker: 0 })
    state = applyTrackingNotice(state, { kind: 'grilleFailed' })
    expect(state).toMatchObject({ held: [true, false], grilleFailed: true, grille: null })
    state = applyTrackingNotice(state, { kind: 'resumed', movedM: 0.031 })
    expect(state.lastMoveM).toBe(0.031)
    state = applyTrackingNotice(state, { kind: 'ended', reason: 'disconnected' })
    expect(state).toMatchObject({ running: false, ended: 'disconnected' })
  })
})

describe('useLiveTrackingSession', () => {
  it('moves the clicks to a new output, and keeps locating at a new level', async () => {
    const start = vi.spyOn(trackingApi, 'trackingStart').mockResolvedValue()
    const output = { outputUid: 'old', outputPair: 0, levelDbfs: -20 }
    const { rerender, result } = renderHook((at) => useLiveTrackingSession(true, at), {
      initialProps: output,
    })
    await waitFor(() => expect(result.current.running).toBe(true))
    rerender({ ...output, levelDbfs: -26 })
    expect(start).toHaveBeenCalledTimes(1)

    const next = { ...output, outputUid: 'new', levelDbfs: -26 }
    rerender(next)
    await waitFor(() => expect(start).toHaveBeenCalledTimes(2))
    expect(start).toHaveBeenLastCalledWith(next, false, null)
    vi.restoreAllMocks()
  })
})
