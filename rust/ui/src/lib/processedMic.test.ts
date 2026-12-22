import { afterEach, describe, expect, it, vi } from 'vitest'
import { doneFor } from '@/test/measureDone'
import { captureProblem } from './autoCapture'
import { measurementClient } from './measureApi'
import { capturePosition } from './roomApi'
import { levelReadingFrom } from './roomApiSurvey'
import { createDraft } from './survey'

/** A comfortable level from a microphone that changes the sound itself. */
const CHECK = {
  rmsDbfs: -20,
  peakDbfs: -9,
  noiseFloorDbfs: -120,
  snrDb: 100,
  clipped: false,
  processed: true,
}

afterEach(() => vi.restoreAllMocks())

describe('a microphone that changes the sound itself', () => {
  it('does not pass the level check, however good or quiet the level looks', () => {
    const reading = levelReadingFrom(CHECK)
    expect(reading.state).toBe('processed')
    expect(reading.fix).toContain('noise suppression')
    expect(levelReadingFrom({ ...CHECK, rmsDbfs: -48 }).state).toBe('processed')
    expect(levelReadingFrom({ ...CHECK, processed: false }).state).toBe('good')
  })

  it.each(['measure.processed_mic', 'measure.takes_disagree'])(
    'refuses a sweep with the warning %s and says what to do',
    async (code) => {
      const message = 'Turn off noise suppression for the microphone.'
      vi.spyOn(measurementClient, 'capture').mockImplementation((request) =>
        Promise.resolve({ ...doneFor(request), warnings: [{ code, message }] }),
      )
      const draft = createDraft()
      await expect(capturePosition(draft, draft.points[0], 'left')).rejects.toMatchObject({
        code,
        message,
      })
      // Measuring again by itself would only repeat the refusal.
      expect(captureProblem({ pointId: 'p0', accepted: false, message, code }, null)).toBeNull()
    },
  )

  it('is found by measuring its first spot twice, and only that one', async () => {
    const wired = vi
      .spyOn(measurementClient, 'capture')
      .mockImplementation(async (request) => doneFor(request))
    const base = createDraft()
    const [seat, next] = base.points
    const repeats = () => wired.mock.calls.at(-1)?.[0].repeats
    await capturePosition(base, seat, 'left')
    expect(repeats()).toBe(2)
    const half = { ...seat, channels: { left: true } }
    await capturePosition({ ...base, points: [half, next] }, half, 'right')
    expect(repeats()).toBe(2)

    const points = [{ ...seat, captured: true, mic: base.setup.inputUid }, next]
    const measured = { ...base, points }
    await capturePosition(measured, next, 'left')
    expect(repeats()).toBe(1)
    // Another microphone has not been checked yet.
    const setup = { ...base.setup, inputUid: 'another' }
    await capturePosition({ ...measured, setup }, next, 'left')
    expect(repeats()).toBe(2)
    // The seat check plays through live audio, where a repeat proves nothing new.
    await capturePosition(base, seat, 'left', undefined, undefined, true)
    expect(repeats()).toBe(1)
  })
})
