import type { SurveyState, VerificationResult } from '@/lib/survey'

/** Where the Apply step is, in the order the phases happen. */
export type ApplyPhase =
  'ready' | 'previous' | 'saving' | 'checking' | 'verified' | 'marginal' | 'failed' | 'worse'

/** How much higher than before the seat RMS must be to count as a regression. */
export const WORSE_RMS_MARGIN_DB = 0.5

/**
 * The Apply step saves and checks automatically, so the phase follows the
 * engine: the sweep of the filter in use, saving and checking while busy, then
 * the seat check judged. A result whose RMS at the seat is higher than before
 * is 'worse', whatever verdict the check itself reported.
 */
export function applyPhase(state: SurveyState): ApplyPhase {
  if (state.busy === 'save') return 'saving'
  if (state.busy === 'verify') return state.savedProfile ? 'checking' : 'previous'
  const result = state.verification
  if (result) {
    if (result.rmsAfterDb > result.rmsBeforeDb + WORSE_RMS_MARGIN_DB) return 'worse'
    if (result.outcome === 'pass') return 'verified'
    if (result.outcome === 'marginal') return 'marginal'
    return 'failed'
  }
  // Saved but not checked yet: the check is on its way.
  return state.savedProfile ? 'checking' : 'ready'
}

export interface SeatOutcome {
  pill: 'Verified' | 'Marginal' | 'Fail'
  tone: 'live' | 'warning' | 'danger'
  title: string
  body: string
}

/** What the seat check says, in the Apply board's words. */
export function seatOutcome(
  phase: 'verified' | 'marginal' | 'failed' | 'worse',
  result: Pick<VerificationResult, 'rmsBeforeDb' | 'rmsAfterDb' | 'comparedWith'>,
): SeatOutcome {
  const closer = result.rmsBeforeDb - result.rmsAfterDb
  const before =
    result.comparedWith === 'previous' ? 'with your previous filter' : 'without correction'
  switch (phase) {
    case 'verified':
      return {
        pill: 'Verified',
        tone: 'live',
        title: `${result.rmsAfterDb.toFixed(1)} dB from target at your seat`,
        body: 'Measured at the seat with the new filter on.',
      }
    case 'worse':
      return {
        pill: 'Fail',
        tone: 'danger',
        title: 'The new filter measured worse',
        body: `At your seat it is ${(-closer).toFixed(1)} dB further from the target than ${before}.`,
      }
    default: {
      const pill = phase === 'marginal' ? 'Marginal' : 'Fail'
      const tone = phase === 'marginal' ? 'warning' : 'danger'
      if (closer < 0.05) {
        return {
          pill,
          tone,
          title: 'No clear improvement',
          body: `At your seat the result is about the same as ${before}. More spots may help.`,
        }
      }
      return {
        pill,
        tone,
        title: 'A small improvement',
        body: `At your seat the result is ${closer.toFixed(1)} dB closer to the target than ${before}. More spots may help.`,
      }
    }
  }
}
