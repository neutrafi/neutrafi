/**
 * Pure helpers for the guided level step ("Set your levels").
 *
 * The step shows one prompt at a time (volume, mic gain on interface mics
 * only, test sound), then one after-test card chosen from the level reading.
 * The prompts' copy lives in LevelStep.tsx; the cards' copy is here, because the
 * phone shows it too.
 */

import { classifyInput } from './deviceHints'
import { parseMicCalibration } from './micFile'
import { savedMicFor, type MicLibrary } from './micLibrary'
import type { MeasureInputDevice } from './measureApi'
import type { ImportedMicInfo, LevelReading, SurveyDraft } from './survey/types'

/**
 * Whether the mic input exposes a gain knob the user can turn. Multi-channel
 * interface inputs do; USB measurement mics, phones and built-in mics have
 * fixed gain, so their prompts skip the gain step.
 */
export type MicGainKind = 'interface' | 'fixed'

/** The prompts shown in order for a mic gain kind. */
export type LevelPromptId = 'volume' | 'gain' | 'test'

/** The after-test card shown once the level check has a result. */
export type AfterTestCase =
  | 'clipInterface'
  | 'clipLowered'
  | 'clipFixed'
  | 'quietInterface'
  | 'quietFixed'
  | 'noisy'
  | 'processed'
  | 'loud'
  | 'good'

/** Test sound and sweep level before anything clipped. */
const TEST_LEVEL_DBFS = -20
/** How far one clipped check lowers the test level. */
const TEST_LEVEL_STEP_DB = 6
/** Quietest test level; below it the bass would drown in room noise. */
const TEST_LEVEL_FLOOR_DBFS = -32

/** The level the test sound and every sweep play at, in dBFS. */
export function testLevelDbfs(draft: Pick<SurveyDraft, 'setup'>): number {
  return draft.setup.testLevelDbfs ?? TEST_LEVEL_DBFS
}

/** The next quieter test level, or null when it is already at the floor. */
export function lowerTestLevel(levelDbfs: number): number | null {
  if (levelDbfs <= TEST_LEVEL_FLOOR_DBFS) return null
  return Math.max(TEST_LEVEL_FLOOR_DBFS, levelDbfs - TEST_LEVEL_STEP_DB)
}

export function micGainKind(
  draft: Pick<SurveyDraft, 'setup'>,
  inputs: ReadonlyArray<MeasureInputDevice>,
): MicGainKind {
  if (draft.setup.micSource === 'phone') return 'fixed'
  const input = inputs.find((device) => device.uid === draft.setup.inputUid)
  return input && classifyInput(input) === 'interface' ? 'interface' : 'fixed'
}

export function levelPrompts(kind: MicGainKind): ReadonlyArray<LevelPromptId> {
  return kind === 'interface' ? ['volume', 'gain', 'test'] : ['volume', 'test']
}

/**
 * The after-test card for a reading. Clipping wins over everything (the mic
 * itself is overloaded), then a mic that changes the sound, then a level too quiet to measure, then a noisy room,
 * then a comfortable-but-loud seat. Only a plain good result counts as
 * accepted; the noisy card is accepted when the user keeps going.
 */
export function afterTest(
  reading: LevelReading,
  kind: MicGainKind,
  splDb: number | null,
  lowered = false,
): AfterTestCase {
  if (readingClipped(reading)) {
    if (kind === 'interface') return 'clipInterface'
    return lowered ? 'clipLowered' : 'clipFixed'
  }
  if (reading.state === 'processed') return 'processed'
  if (reading.state === 'too-quiet') {
    return kind === 'interface' ? 'quietInterface' : 'quietFixed'
  }
  if (reading.state === 'noisy') return 'noisy'
  if (splDb !== null && splDb > 85) return 'loud'
  return 'good'
}

/**
 * What each after-test card asks for. A fixed-gain mic that clips gets a
 * quieter test sound (and quieter sweeps) by itself; only at the quietest test
 * level does the card ask the person to move the mic or turn the speakers down.
 */
export const AFTER_TEST_BODY: Record<AfterTestCase, string> = {
  clipInterface: 'The mic was overloaded. Turn the gain down a little.',
  clipLowered: 'The mic was overloaded, so the test now plays quieter.',
  clipFixed:
    'The mic was overloaded. Move it a little further from the speaker or turn the speakers down.',
  quietInterface: 'The test was too quiet to measure the bass.',
  quietFixed: 'The test was too quiet to measure the bass.',
  noisy:
    'Something is noisy (fan, AC, traffic?). Quiet it, or keep going. A sweep the noise spoils is refused.',
  processed:
    'Turn off noise suppression, echo cancellation and automatic gain for it, or go back and choose another microphone. Then test again.',
  loud: 'That is louder than 85 dB, which is not safe for long. Turn the speakers down.',
  good: 'Your level is good for measuring.',
}

const AFTER_TEST_TITLE: Record<Exclude<AfterTestCase, 'loud' | 'good'>, string> = {
  clipInterface: 'Lower the mic gain',
  clipLowered: 'Test level lowered',
  clipFixed: 'Move the mic back',
  quietInterface: 'Raise the mic gain',
  quietFixed: 'Turn the speakers up a little',
  noisy: 'The room is noisy',
  processed: 'The microphone changes the sound',
}

/** The card's title; loud and good name the sound level when the mic's sensitivity is known. */
export function afterTestTitle(id: AfterTestCase, splDb: number | null): string {
  if (id !== 'loud' && id !== 'good') return AFTER_TEST_TITLE[id]
  if (splDb === null) return AFTER_TEST_BODY.good
  return id === 'loud'
    ? `${Math.round(splDb)} dB at your seat`
    : `${Math.round(splDb)} dB at your seat (comfortable: 70–80 dB)`
}

export function readingClipped(reading: LevelReading): boolean {
  return reading.state === 'clipping' || reading.clipping !== 'none'
}

/**
 * The sound level at the seat in dB SPL, or null without a known sensitivity.
 *
 * `sensitivity` is the calibration file's sensitivity in dBFS at 94 dB SPL
 * (`MicCalibration.sensitivityDb`, `SavedMic.sensitivityDb`), so the seat
 * level is the measured dBFS shifted by the mic's absolute calibration.
 * Never report an SPL without it.
 */
export function seatSplDb(reading: LevelReading, sensitivity: number | null): number | null {
  if (sensitivity === null || !Number.isFinite(sensitivity)) return null
  return reading.levelDb + 94 - sensitivity
}

/**
 * The sensitivity of the calibration file the draft is measuring with, or
 * null when there is no active file or the file carries no sensitivity. The
 * draft keeps only the import summary, so the value comes from the mic
 * library entry the file was saved to, falling back to parsing its text.
 */
export function micSensitivityDb(
  draft: Pick<SurveyDraft, 'micId' | 'importedMic'>,
  library: MicLibrary,
): number | null {
  const imported: ImportedMicInfo | null | undefined =
    draft.micId === 'imported' ? draft.importedMic : null
  if (!imported) return null
  const saved = savedMicFor(library, imported)
  if (!saved) return null
  if (saved.sensitivityDb !== null && Number.isFinite(saved.sensitivityDb)) {
    return saved.sensitivityDb
  }
  const parsed = parseMicCalibration(saved.calibrationText, saved.fileName)
  return parsed.ok ? parsed.calibration.sensitivityDb : null
}
