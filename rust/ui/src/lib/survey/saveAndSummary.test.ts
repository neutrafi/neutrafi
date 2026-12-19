import { afterEach, describe, expect, it, vi } from 'vitest'
import { measureErrorCopy, measureErrorDetail } from '@/lib/measureApi'
import { ApiError } from '@/lib/api'
import { curveSummary } from './curves'
import { writeJson } from './storage'

afterEach(() => {
  vi.restoreAllMocks()
  window.localStorage.clear()
})

describe('writeJson', () => {
  it('reports a successful save', () => {
    expect(writeJson('neutrafi.test.key', { a: 1 })).toBe(true)
    expect(window.localStorage.getItem('neutrafi.test.key')).toBe('{"a":1}')
  })

  it('reports a failed save instead of claiming success', () => {
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('quota exceeded')
    })
    expect(writeJson('neutrafi.test.key', { a: 1 })).toBe(false)
  })
})

describe('curveSummary', () => {
  it('names the peak and the dip with their frequencies', () => {
    expect(
      curveSummary([
        { hz: 100, db: 1.25 },
        { hz: 2000, db: 6 },
        { hz: 12000, db: -3.5 },
      ]),
    ).toBe('Highest 6.0 dB at 2 kHz, lowest -3.5 dB at 12 kHz.')
  })

  it('is empty for an empty curve', () => {
    expect(curveSummary([])).toBe('')
  })
})

describe('device errors', () => {
  const coreAudio = new ApiError({
    code: 'measure.core_audio',
    message: 'Core Audio: error -10863',
  })

  it('shows a plain sentence and keeps the raw text for a disclosure', () => {
    expect(measureErrorCopy(coreAudio)).not.toContain('Core Audio')
    expect(measureErrorDetail(coreAudio)).toBe('Core Audio: error -10863')
  })

  it('has no raw detail for other errors', () => {
    const cancelled = new ApiError({ code: 'measure.cancelled', message: 'cancelled' })
    expect(measureErrorDetail(cancelled)).toBeNull()
  })
})
