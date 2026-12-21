import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { VolumeThrottle } from './volumeThrottle'

function recorder() {
  const written: number[] = []
  return {
    written,
    commit: (value: number) => {
      written.push(value)
    },
  }
}

describe('VolumeThrottle', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    vi.setSystemTime(new Date('2026-01-01T00:00:00Z'))
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('writes a single value immediately so a click is not delayed', async () => {
    const sink = recorder()
    const throttle = new VolumeThrottle({ commit: sink.commit })
    throttle.push(42)
    await throttle.flush()
    expect(sink.written).toEqual([42])
  })

  it('bounds writes during a rapid drag and keeps the last value', async () => {
    const sink = recorder()
    const throttle = new VolumeThrottle({ intervalMs: 30, commit: sink.commit })
    for (let value = 0; value <= 100; value++) throttle.push(value)

    // The first event is written immediately (on the next microtask); the
    // rest collapse to one tick.
    await vi.advanceTimersByTimeAsync(0)
    expect(sink.written).toEqual([0])
    await vi.advanceTimersByTimeAsync(30)
    expect(sink.written).toEqual([0, 100])
    expect(sink.written.length).toBeLessThanOrEqual(2)
  })

  it('commits the latest value on release even inside the throttle window', async () => {
    const sink = recorder()
    const throttle = new VolumeThrottle({ intervalMs: 30, commit: sink.commit })
    throttle.push(10)
    await vi.advanceTimersByTimeAsync(0)
    expect(sink.written).toEqual([10])

    throttle.push(20)
    throttle.push(70)
    await vi.advanceTimersByTimeAsync(10)
    expect(sink.written).toEqual([10])

    await throttle.flush()
    expect(sink.written).toEqual([10, 70])
    expect(vi.getTimerCount()).toBe(0)
  })

  it('does not repeat a value when flush has nothing new', async () => {
    const sink = recorder()
    const throttle = new VolumeThrottle({ intervalMs: 30, commit: sink.commit })
    throttle.push(55)
    await throttle.flush()
    await throttle.flush()
    expect(sink.written).toEqual([55])
  })

  it('sends the same level again after the device changed outside the throttle', async () => {
    const sink = recorder()
    const throttle = new VolumeThrottle({ intervalMs: 30, commit: sink.commit })
    throttle.push(50)
    await throttle.flush()
    // Volume keys moved the output to 30 without touching this throttle.
    throttle.push(50)
    await throttle.flush()
    expect(sink.written).toEqual([50, 50])
  })

  it('retries a refused value and keeps writing after a rejected commit', async () => {
    const written: number[] = []
    let fail = true
    const throttle = new VolumeThrottle({
      intervalMs: 30,
      commit: (value) => {
        written.push(value)
        if (fail) {
          fail = false
          return Promise.reject(new Error('refused'))
        }
        return Promise.resolve()
      },
    })
    throttle.push(50)
    await throttle.flush()
    throttle.push(50)
    await throttle.flush()
    throttle.push(60)
    await throttle.flush()
    expect(written).toEqual([50, 50, 60])
  })

  it('coalesces a burst that arrives while a write is in flight', async () => {
    const written: number[] = []
    const gate: { release?: () => void } = {}
    const throttle = new VolumeThrottle({
      intervalMs: 30,
      commit: (value) => {
        written.push(value)
        if (value !== 1) return Promise.resolve()
        return new Promise<void>((resolve) => {
          gate.release = resolve
        })
      },
    })

    throttle.push(1)
    throttle.push(2)
    throttle.push(3)
    await vi.advanceTimersByTimeAsync(30)
    // The second write waits for the first commit to settle.
    expect(written).toEqual([1])
    gate.release?.()
    await vi.advanceTimersByTimeAsync(0)
    expect(written).toEqual([1, 3])
    await throttle.flush()
    expect(written).toEqual([1, 3])
  })

  it('cancel drops a pending write without sending it', async () => {
    const sink = recorder()
    const throttle = new VolumeThrottle({ intervalMs: 30, commit: sink.commit })
    throttle.push(5)
    throttle.push(6)
    throttle.cancel()
    await vi.advanceTimersByTimeAsync(60)
    expect(sink.written).toEqual([5])
    expect(vi.getTimerCount()).toBe(0)
  })
})
