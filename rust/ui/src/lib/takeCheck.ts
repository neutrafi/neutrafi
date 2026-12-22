import type { MeasureCapture, MeasureWarning } from './measureApi'
import type { SurveyDraft, SurveyPoint } from './survey/types'
import { micKey } from './survey/surveyMic'

/** Why a spot takes longer than the others, shown beside it. */
export const MEASURED_TWICE =
  'This spot takes longer: every sweep plays twice, to check that the microphone does not change the sound.'

/**
 * The first spot a microphone measures plays every sweep twice. Noise
 * suppression and automatic gain never treat two sweeps alike.
 */
export function isMeasuredTwice(draft: SurveyDraft, point: Pick<SurveyPoint, 'id'>): boolean {
  const mic = micKey(draft.setup)
  return (
    draft.points.some(({ id }) => id === point.id) &&
    !draft.points.some((spot) => spot.captured && (spot.mic ?? mic) === mic)
  )
}

/** The same limit as `takes_disagree` in `nf-measure`, which compares wired takes. */
const MAX_CHANGE_DB = 3

/** The warning for two equal phone sweeps that differ in level or in shape; null when they agree. */
export function phoneTakesDisagree(
  first: MeasureCapture,
  second: MeasureCapture,
): MeasureWarning | null {
  const differences = first.preview.flatMap(({ hz, db }, index) => {
    const other = second.preview[index]
    return other && hz >= 200 && hz <= 10_000 ? [db - other.db] : []
  })
  const count = Math.max(1, differences.length)
  const mean = differences.reduce((sum, value) => sum + value, 0) / count
  const spread = differences.reduce((sum, value) => sum + (value - mean) ** 2, 0) / count
  if (
    Math.abs(first.levelDb - second.levelDb) <= MAX_CHANGE_DB &&
    Math.sqrt(spread) <= MAX_CHANGE_DB
  ) {
    return null
  }
  return {
    code: 'measure.takes_disagree',
    message:
      'Two equal sweeps came back different. Keep the phone still, leave the volume alone and measure again. If it happens again, the phone changes the sound itself: use another microphone.',
  }
}
