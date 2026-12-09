/**
 * Pure helpers for the guided level step ("Set your levels").
 *
 * The step shows one prompt at a time (volume, mic gain on interface mics
 * only, test sound), then one after-test card chosen from the level reading.
 * The copy for every prompt and card lives in LevelStep.tsx; this module only
 * decides which prompt and which card apply.
 */

import { classifyInput } from './deviceHints'
import { parseMicCalibration } from './micFile'
import type { MicLibrary } from './micLibrary'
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
  'clipInterface' | 'clipFixed' | 'quietInterface' | 'quietFixed' | 'noisy' | 'loud' | 'good'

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
 * itself is overloaded), then a level too quiet to measure, then a noisy room,
 * then a comfortable-but-loud seat. Only a plain good result counts as
 * accepted; the noisy card is accepted when the user keeps going.
 */
export function afterTest(
  reading: LevelReading,
  kind: MicGainKind,
  splDb: number | null,
): AfterTestCase {
  if (reading.state === 'clipping' || reading.clipping !== 'none') {
    return kind === 'interface' ? 'clipInterface' : 'clipFixed'
  }
  if (reading.state === 'too-quiet') {
    return kind === 'interface' ? 'quietInterface' : 'quietFixed'
  }
  if (reading.state === 'noisy') return 'noisy'
  if (splDb !== null && splDb > 85) return 'loud'
  return 'good'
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
  const saved = library.mics.find((mic) => mic.fileName === imported.fileName) ?? null
  if (!saved) return null
  if (saved.sensitivityDb !== null && Number.isFinite(saved.sensitivityDb)) {
    return saved.sensitivityDb
  }
  const parsed = parseMicCalibration(saved.calibrationText, saved.fileName)
  return parsed.ok ? parsed.calibration.sensitivityDb : null
}
