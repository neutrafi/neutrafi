/**
 * Pure state helpers for "Find your speakers" (the grille hold). The phases
 * only describe what the person sees; positions guide the user and never
 * weight or select captures (positioning rule R1–R6).
 */

/** Where the grille check is, or `manual` without live locating. */
export type SpeakerPhase = 'left' | 'leftFound' | 'bothFound' | 'swapped' | 'failed' | 'manual'

/** The live-locating fields the speakers step reads. */
export interface SpeakerTracking {
  running: boolean
  held: readonly [boolean, boolean]
  grille: { spacingM: number; swapped: boolean } | null
  grilleFailed: boolean
}

export function speakerPhase(tracking: SpeakerTracking | null): SpeakerPhase {
  if (!tracking?.running) return 'manual'
  if (tracking.grilleFailed) return 'failed'
  if (tracking.grille) return tracking.grille.swapped ? 'swapped' : 'bothFound'
  return tracking.held[0] ? 'leftFound' : 'left'
}

/**
 * Title of the Silent card after a failed grille check. The desktop does not
 * say which side failed, so blame the side whose hold did not complete, or
 * say nothing was heard when neither is known.
 */
export function silentTitle(held: readonly [boolean, boolean]): string {
  if (held[0] && !held[1]) return 'No sound from the right speaker'
  if (!held[0] && held[1]) return 'No sound from the left speaker'
  return 'No clicks heard'
}

/**
 * The reference speakers one live phase confirms for the survey draft: only
 * a clean grille (both holds in, not swapped) counts. The footer's Continue
 * rule reads these from the draft.
 */
export function confirmedAnchors(phase: SpeakerPhase): string[] {
  return phase === 'bothFound' ? ['left', 'right'] : []
}
