import { describe, expect, it } from 'vitest'
import { doneFor } from '@/test/measureDone'
import type { MeasureCapture } from './measureApi'
import { phoneTakesDisagree } from './takeCheck'

const target = { surveyId: 's', pointId: 'p0', channel: 'left' as const, label: 'Seat' }
const capture = doneFor({ outputUid: 'out', inputUid: 'in', capture: target } as never).capture!

/** A sweep at `levelDb` with the curve `db`, on a log grid from 20 Hz to 20 kHz. */
function take(levelDb: number, db: (hz: number) => number): MeasureCapture {
  const preview = Array.from({ length: 48 }, (_, index) => {
    const hz = 20 * 1000 ** (index / 47)
    return { hz, db: db(hz) }
  })
  return { ...capture, levelDb, preview }
}

describe('two equal phone sweeps', () => {
  const room = take(-20, (hz) => Math.sin(hz / 300))

  it('agree within the spread of a real room', () => {
    expect(phoneTakesDisagree(room, room)).toBeNull()
    // Bass and top treble hold little sweep over the room noise.
    const noisy = take(-21, (hz) => Math.sin(hz / 300) + (hz < 150 || hz > 11_000 ? 12 : 0.3))
    expect(phoneTakesDisagree(room, noisy)).toBeNull()
  })

  it('disagree when the level or the shape changed', () => {
    const code = { code: 'measure.takes_disagree' }
    expect(
      phoneTakesDisagree(
        room,
        take(-15, (hz) => Math.sin(hz / 300)),
      ),
    ).toMatchObject(code)
    const gated = take(-20, (hz) => Math.sin(hz / 300) - (hz > 2_000 ? 9 : 0))
    expect(phoneTakesDisagree(room, gated)).toMatchObject(code)
  })
})
