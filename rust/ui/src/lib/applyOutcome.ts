import type { SurveyState } from '@/lib/survey'

/** Where the Apply step is, in the order the phases happen. */
export type ApplyPhase =
  'ready' | 'saving' | 'checking' | 'verified' | 'marginal' | 'failed' | 'worse'

/** How much higher than before the seat RMS must be to count as a regression. */
export const WORSE_RMS_MARGIN_DB = 0.5

/**
 * The Apply step saves and checks automatically, so the phase follows the
 * engine: saving and checking while busy, then the seat check judged. A
 * result whose RMS at the seat is higher than before the correction is
 * 'worse', whatever verdict the check itself reported.
 */
export function applyPhase(state: SurveyState): ApplyPhase {
  if (state.busy === 'save') return 'saving'
  if (state.busy === 'verify') return 'checking'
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
