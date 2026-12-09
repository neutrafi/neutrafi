import { MIC_RANGE_HZ, STRENGTH_PRESETS, micRangeFor } from '@/lib/strength'
import { roomPresetName } from '@/lib/roomTargets'
import { formatTargetDb } from '@/lib/target'
import type { SurveyState } from '@/lib/survey'

/** "20 Hz–10 kHz" */
export function rangeText({ minHz, maxHz }: { minHz: number; maxHz: number }): string {
  const hz = (value: number) => (value >= 1000 ? `${value / 1000} kHz` : `${value} Hz`)
  return `${hz(minHz)}–${hz(maxHz)}`
}

export function targetName(state: SurveyState): string {
  return state.draft.roomTarget.custom ? 'Custom' : roomPresetName(state.draft.roomTarget.preset)
}

export function strengthName(state: SurveyState): string {
  return STRENGTH_PRESETS[state.draft.correction.strength].label
}

/** The designed filter as label/value rows ("This filter" on Listen). */
export function filterRows(state: SurveyState): Array<[string, string]> {
  const design = state.design
  return [
    ['Target', targetName(state)],
    ['Strength', strengthName(state)],
    ['Range', rangeText(MIC_RANGE_HZ[micRangeFor(state.draft)])],
    ['Bands', design ? String(design.bands) : '—'],
    ['Latency', design ? `${design.latencyMs.toFixed(1)} ms` : '—'],
    ['Safety gain', design ? `${formatTargetDb(design.safetyGainDb)} dB` : '—'],
  ]
}
