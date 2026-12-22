import type { CorrectionSnapshot } from '@/types'

/** Factual line for the Safety meter: the largest boost Correction applies now. */
export function headroomDetail(snapshot: CorrectionSnapshot | null): string | undefined {
  if (!snapshot || snapshot.stageCount === 0) return undefined
  if (!snapshot.settings.enabled || snapshot.bypassed) return undefined
  const sign = snapshot.peakGainDb >= 0 ? '+' : '−'
  const hz = Math.round(snapshot.peakFrequencyHz)
  return `Largest boost ${sign}${Math.abs(snapshot.peakGainDb).toFixed(1)} dB at ${hz} Hz`
}
