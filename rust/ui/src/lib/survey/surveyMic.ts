import type { MeasureInputDevice } from '@/lib/measureApi'
import type { ImportedMicInfo, SurveyDraft, SurveySetup, SurveyState } from './types'

/** A phone that has not given its id yet. */
const UNKNOWN_PHONE = 'phone'
const PHONE_WITH_ID = 'phone:'

const isPhone = (mic: string) => mic === UNKNOWN_PHONE || mic.startsWith(PHONE_WITH_ID)

/** The microphone a setup measures with: an input's uid, or `phone:` and the phone's id. */
export function micKey(setup: SurveySetup): string {
  if (setup.micSource !== 'phone') return setup.inputUid
  return setup.phoneId ? `${PHONE_WITH_ID}${setup.phoneId}` : UNKNOWN_PHONE
}

const isMeasured = (draft: SurveyDraft) => draft.points.some((point) => point.captured)

/** The rate every phone records at. */
const PHONE_SAMPLE_RATE = 48_000

/** The setup with `device` as its input. Spots at two rates cannot be averaged, so the first one sets it. */
export function withInput(draft: SurveyDraft, device: MeasureInputDevice): SurveySetup {
  return {
    ...draft.setup,
    input: device.name,
    inputUid: device.uid,
    inputChannels: device.inputChannels,
    sampleRate: isMeasured(draft) ? draft.setup.sampleRate : Math.round(device.nominalSampleRate),
  }
}

/** Why a phone cannot measure the spots that are left; null when it can. */
export function phoneRateConflict(draft: SurveyDraft): string | null {
  const rate = draft.setup.sampleRate || PHONE_SAMPLE_RATE
  if (!isMeasured(draft) || rate === PHONE_SAMPLE_RATE) return null
  return `A phone records at 48 kHz, and your spots are at ${rate / 1000} kHz. Start over to use the phone.`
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

/** Whether a phone without a calibration file measures now, or measured a spot in use. */
export function phoneWithoutFile(draft: SurveyDraft): boolean {
  if (isPhone(micKey(draft.setup)) && !currentMicFile(draft)) return true
  return draft.points.some(
    ({ id, captured, active, mic }) =>
      captured && active && mic !== undefined && isPhone(mic) && !micFileOfSpot(draft, id),
  )
}

/** `draft` with `phone` in place of the phone that had not given its id. */
function withPhoneId(draft: SurveyDraft, phone: string): SurveyDraft {
  const known = <T extends string | undefined>(mic: T) => (mic === UNKNOWN_PHONE ? phone : mic)
  return {
    ...draft,
    levelMic: known(draft.levelMic),
    earlierMics:
      draft.earlierMics &&
      Object.fromEntries(
        Object.entries(draft.earlierMics).map(([mic, file]) => [known(mic), file]),
      ),
    points: draft.points.map((point) =>
      point.mic === UNKNOWN_PHONE ? { ...point, mic: phone } : point,
    ),
    setup: { ...draft.setup, flatMicFor: known(draft.setup.flatMicFor) },
  }
}

/**
 * Apply a setup that may name another microphone. A calibration file belongs to
 * one mic: the old file stays with the spots it measured, and a mic this survey
 * used before gets its own file back. A phone that gives its id is no other mic.
 */
export function withSetup(draft: SurveyDraft, setup: SurveySetup): SurveyDraft {
  const before = micKey(draft.setup)
  const to = micKey(setup)
  const phone = [before, to].find((mic) => mic.startsWith(PHONE_WITH_ID))
  const next = phone ? withPhoneId({ ...draft, setup }, phone) : { ...draft, setup }
  const from = before === UNKNOWN_PHONE && phone ? phone : before
  if (!from || from === to) return next
  const earlierMics = { ...next.earlierMics, [from]: currentMicFile(draft) }
  const file = earlierMics[to] ?? null
  // Setup offers a phone's calibration itself, so only a phone that takes over is asked for it.
  const takesOver = !isPhone(to) || isPhone(from) || isMeasured(draft)
  return {
    ...next,
    setup: { ...next.setup, askMicFile: !(to in earlierMics) && takesOver },
    earlierMics,
    levelMic: next.levelMic ?? from,
    importedMic: file,
    micId: file ? 'imported' : 'native',
    points: next.points.map((point) =>
      point.captured
        ? { ...point, mic: point.mic ?? from }
        : // A spot with one speaker left to measure starts again with the new mic.
          { ...point, channels: {} },
    ),
  }
}

/** Whether a level of `levelMic` holds for `setup`. A phone without an id may be this one. */
function levelHolds(levelMic: string, setup: SurveySetup): boolean {
  const mic = micKey(setup)
  return levelMic === mic || (levelMic === UNKNOWN_PHONE && isPhone(mic))
}

/** The level results that stay valid with `setup`: a level belongs to the mic it was read with. */
export function keptLevel(state: SurveyState, setup: SurveySetup): Partial<SurveyState> {
  return levelHolds(micKey(state.draft.setup), setup) ? {} : { level: null, levelAccepted: false }
}

/** Whether measuring waits for the level check of a mic that replaced another. */
export function levelCheckNeeded(draft: SurveyDraft): boolean {
  return draft.levelMic !== undefined && !levelHolds(draft.levelMic, draft.setup)
}

/** Whether measuring waits for the calibration file of a mic that replaced another. */
export function micFileNeeded(draft: SurveyDraft): boolean {
  const { askMicFile, flatMicFor } = draft.setup
  return askMicFile === true && !currentMicFile(draft) && flatMicFor !== micKey(draft.setup)
}
