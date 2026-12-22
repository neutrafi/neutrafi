import type { ImportedMicInfo, SurveyDraft, SurveySetup, SurveyState } from './types'

/** The microphone a setup measures with: an input's uid, or `phone`. */
export function micKey(setup: SurveySetup): string {
  return setup.micSource === 'phone' ? 'phone' : setup.inputUid
}

/** The calibration file of the mic that measures `draft`; null for an uncalibrated mic. */
export function currentMicFile(draft: SurveyDraft): ImportedMicInfo | null {
  return draft.micId === 'imported' ? (draft.importedMic ?? null) : null
}

/** The calibration file of the mic that measured a spot. */
export function micFileOfSpot(draft: SurveyDraft, pointId: string): ImportedMicInfo | null {
  const mic = draft.points.find((point) => point.id === pointId)?.mic
  return !mic || mic === micKey(draft.setup)
    ? currentMicFile(draft)
    : (draft.earlierMics?.[mic] ?? null)
}

/**
 * Apply a setup that may name another microphone. A calibration file belongs to
 * one mic: the old file stays with the spots it measured, and a mic this survey
 * used before gets its own file back.
 */
export function withSetup(draft: SurveyDraft, setup: SurveySetup): SurveyDraft {
  const from = micKey(draft.setup)
  const to = micKey(setup)
  if (!from || from === to) return { ...draft, setup }
  const earlierMics = { ...draft.earlierMics, [from]: currentMicFile(draft) }
  const file = earlierMics[to] ?? null
  return {
    ...draft,
    setup: { ...setup, askMicFile: !(to in earlierMics) && to !== 'phone' },
    earlierMics,
    levelMic: draft.levelMic ?? from,
    importedMic: file,
    micId: file ? 'imported' : 'native',
    points: draft.points.map((point) =>
      point.captured
        ? { ...point, mic: point.mic ?? from }
        : // A spot with one speaker left to measure starts again with the new mic.
          { ...point, channels: {} },
    ),
  }
}

/** The mic a level belongs to: `micKey`, and which phone it was. */
export function levelKey(setup: SurveySetup): string {
  const mic = micKey(setup)
  return mic === 'phone' && setup.phoneId ? `phone:${setup.phoneId}` : mic
}

/** Whether a level of `levelMic` holds for `setup`. A phone without an id may be this one. */
function levelHolds(levelMic: string, setup: SurveySetup): boolean {
  return levelMic === levelKey(setup) || (levelMic === 'phone' && micKey(setup) === 'phone')
}

/** The level results that stay valid with `setup`: a level belongs to the mic it was read with. */
export function keptLevel(state: SurveyState, setup: SurveySetup): Partial<SurveyState> {
  return levelHolds(levelKey(state.draft.setup), setup) ? {} : { level: null, levelAccepted: false }
}

/** Whether measuring waits for the level check of a mic that replaced another. */
export function levelCheckNeeded(draft: SurveyDraft): boolean {
  return draft.levelMic !== undefined && !levelHolds(draft.levelMic, draft.setup)
}

/** Whether measuring waits for the calibration file of a mic that replaced another. */
export function micFileNeeded(draft: SurveyDraft): boolean {
  const { askMicFile, flatMicFor, inputUid } = draft.setup
  return askMicFile === true && !currentMicFile(draft) && flatMicFor !== inputUid
}
