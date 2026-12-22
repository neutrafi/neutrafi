/**
 * Pure state helpers for "Find your speakers" (the grille hold). The phases
 * only describe what the person sees; positions guide the user and never
 * weight or select captures.
 */
import type { SurveyState } from './survey'

/** Where the grille check is, or `manual` without live locating. */
export type SpeakerPhase =
  'starting' | 'left' | 'leftFound' | 'bothFound' | 'swapped' | 'failed' | 'manual'

/** The live-locating fields the speakers step reads. */
export interface SpeakerTracking {
  running: boolean
  starting?: boolean
  held: readonly [boolean, boolean]
  grille: { spacingM: number; swapped: boolean } | null
  grilleFailed: boolean
}

export function speakerPhase(tracking: SpeakerTracking | null): SpeakerPhase {
  if (!tracking?.running) return tracking?.starting ? 'starting' : 'manual'
  if (tracking.grilleFailed) return 'failed'
  if (tracking.grille) return tracking.grille.swapped ? 'swapped' : 'bothFound'
  return tracking.held[0] ? 'leftFound' : 'left'
}

/** Why locating never tried to start. */
export function notStartedReason({ demo, draft }: Pick<SurveyState, 'demo' | 'draft'>): string {
  const { micSource, inputUid, outputUid } = draft.setup
  if (demo) return 'The demo plays no sound.'
  if (micSource === 'phone') return 'Connect your phone. Locating then starts by itself.'
  // With both devices chosen only the browser preview does not start.
  return inputUid && outputUid
    ? 'The preview plays no sound.'
    : 'Choose a microphone and speakers in Setup.'
}

/** Why locating stopped or failed to start, or null when it never tried. */
export function stoppedReason(
  tracking: { error: string | null; ended: string | null } | null,
): string | null {
  if (tracking?.error) return tracking.error
  return tracking?.ended ? 'The microphone or the speakers stopped.' : null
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
