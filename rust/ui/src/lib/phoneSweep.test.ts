import { afterEach, describe, expect, it, vi } from 'vitest'
import { followPhoneSweep, sweepProgress, type SweepStarted } from './phoneSweep'

function sweepStarted(pointId: string, durationMs: number): SweepStarted {
  return { type: 'sweepStarted', surveyId: 'srv_test', pointId, durationMs }
}

afterEach(() => {
  vi.useRealTimers()
})

describe('sweepProgress', () => {
  it('maps elapsed time onto 0..SWEEP_PROGRESS_CAP', () => {
    expect(sweepProgress(0, 1000, 500)).toBe(0.5)
    expect(sweepProgress(0, 1000, 5000)).toBe(0.95)
    expect(sweepProgress(1000, 1000, 0)).toBe(0)
    expect(sweepProgress(0, 0, 10)).toBe(0)
  })
})

describe('followPhoneSweep', () => {
  it('ticks progress for its own point until the stop function runs', async () => {
    vi.useFakeTimers()
    vi.setSystemTime(1_000_000)
    let emit: ((event: SweepStarted) => void) | undefined
    const unlisten = vi.fn()
    const subscribe = vi.fn(async (cb: (event: SweepStarted) => void) => {
      emit = cb
      return unlisten
    })
    const reported: number[] = []
    const stop = await followPhoneSweep('p1', (progress) => reported.push(progress), subscribe)
    expect(subscribe).toHaveBeenCalledTimes(1)

    // Another point's sweep says nothing about this recording.
    emit?.(sweepStarted('p0', 1000))
    expect(reported).toEqual([])

    emit?.(sweepStarted('p1', 1000))
    expect(reported).toEqual([0])
    vi.advanceTimersByTime(500)
    expect(reported.at(-1)).toBeCloseTo(0.5, 1)

    stop()
    expect(unlisten).toHaveBeenCalledTimes(1)
    const settled = reported.length
    vi.advanceTimersByTime(500)
    expect(reported).toHaveLength(settled)
  })
})
