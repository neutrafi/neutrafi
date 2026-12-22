import type { SurveyDraft, SurveyRoomCaps } from '@/lib/survey/types'

/** How strongly the room correction follows the target. */
export type StrengthPreset = 'gentle' | 'normal' | 'strong'

/** Which frequency range the mic can be trusted for. */
export type MicRange = 'calibrated' | 'phoneBass'

export const DEFAULT_STRENGTH: StrengthPreset = 'normal'

export interface StrengthValues {
  label: string
  description: string
  maxBoostDb: number
  maxCutDb: number
  maxBands: number
  amount: number
}

/** Strength presets. */
export const STRENGTH_PRESETS: Record<StrengthPreset, StrengthValues> = {
  gentle: {
    label: 'Gentle',
    description: "Tames the worst peaks and keeps most of the room's character.",
    maxBoostDb: 1.5,
    maxCutDb: 6,
    maxBands: 8,
    amount: 0.7,
  },
  normal: {
    label: 'Normal',
    description: 'Balanced correction for most rooms.',
    maxBoostDb: 3,
    maxCutDb: 12,
    maxBands: 16,
    amount: 1,
  },
  strong: {
    label: 'Strong',
    description: 'Follows the target closely and allows more boost.',
    maxBoostDb: 6,
    maxCutDb: 12,
    maxBands: 16,
    amount: 1,
  },
}

/** The designer takes no smaller share of the way to the target, in percent. */
export const MIN_AMOUNT = 10

/** Design range per mic kind. */
export const MIC_RANGE_HZ: Record<MicRange, { minHz: number; maxHz: number }> = {
  calibrated: { minHz: 20, maxHz: 10_000 },
  phoneBass: { minHz: 20, maxHz: 350 },
}

/** Designer caps for a strength preset and mic range. */
export function strengthCaps(preset: StrengthPreset, range: MicRange): SurveyRoomCaps {
  const values = STRENGTH_PRESETS[preset]
  const { minHz, maxHz } = MIC_RANGE_HZ[range]
  return {
    maxBoostDb: values.maxBoostDb,
    maxCutDb: values.maxCutDb,
    maxBands: values.maxBands,
    amount: values.amount,
    minHz,
    maxHz,
    nullDepthDb: 6,
    nullWidthOctaves: 1 / 6,
    maxQ: 18,
  }
}

export interface CorrectionRange {
  minHz: number
  maxHz: number
}

/** The range automatic follows for the draft's microphone. */
export function automaticRange(
  draft: Pick<SurveyDraft, 'setup' | 'importedMic' | 'correction'>,
): CorrectionRange {
  return MIC_RANGE_HZ[micRangeFor(draft)]
}

/** Why a custom range is invalid, or null when it fits the microphone. */
export function validateCorrectionRange(
  range: CorrectionRange,
  micRange: CorrectionRange,
): string | null {
  if (!Number.isFinite(range.minHz) || !Number.isFinite(range.maxHz)) {
    return 'Enter both range frequencies in Hz.'
  }
  if (range.minHz < 20 || range.maxHz > 20_000) {
    return 'Range must stay between 20 Hz and 20 kHz.'
  }
  if (range.minHz >= range.maxHz) {
    return 'Range start must be below range end.'
  }
  if (range.minHz < micRange.minHz || range.maxHz > micRange.maxHz) {
    return `Keep the range within ${micRange.minHz}–${micRange.maxHz} Hz for this microphone.`
  }
  return null
}

/** The range the filter designs over: the custom range when valid, else automatic. */
export function correctionRange(
  draft: Pick<SurveyDraft, 'setup' | 'importedMic' | 'correction'>,
): CorrectionRange {
  const automatic = automaticRange(draft)
  const custom = draft.correction.rangeHz
  return custom && validateCorrectionRange(custom, automatic) === null ? custom : automatic
}

/**
 * Which range a survey designs over: a phone without a calibration file is
 * trusted only in the bass region unless the person switched to full range.
 */
export function micRangeFor(
  draft: Pick<SurveyDraft, 'setup' | 'importedMic' | 'correction'>,
): MicRange {
  return draft.setup.micSource === 'phone' && !draft.importedMic && !draft.correction.fullRange
    ? 'phoneBass'
    : 'calibrated'
}
