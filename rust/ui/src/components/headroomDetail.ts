import type { CorrectionSnapshot } from '@/types'

/** Factual line for the Safety meter: the largest boost Correction applies now. */
export function headroomDetail(snapshot: CorrectionSnapshot | null): string | undefined {
  if (!snapshot || snapshot.stageCount === 0) return undefined
  if (!snapshot.settings.enabled || snapshot.bypassed) return undefined
  if (snapshot.peakGainDb < 0.05) return 'No boost'
  const hz = Math.round(snapshot.peakFrequencyHz)
  return `Largest boost +${snapshot.peakGainDb.toFixed(1)} dB at ${hz} Hz`
}
