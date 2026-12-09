import type { SurveyRoomCaps } from '@/lib/survey/types'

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

/** Strength presets (plan §10). */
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

/** Design range per mic kind (plan §10). */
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
