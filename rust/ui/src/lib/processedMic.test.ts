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
})
