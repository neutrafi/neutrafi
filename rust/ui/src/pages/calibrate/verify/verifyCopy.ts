import type { SeatOutcome } from '@/lib/applyOutcome'
import type { VerificationResult } from '@/lib/survey'

export function verificationPhase(
  result: VerificationResult,
): 'verified' | 'marginal' | 'failed' | 'worse' {
  if (result.rmsAfterDb > result.rmsBeforeDb + 0.5) return 'worse'
  if (result.outcome === 'pass') return 'verified'
  if (result.outcome === 'marginal') return 'marginal'
  return 'failed'
}

export function verifyOutcome(
  phase: 'verified' | 'marginal' | 'failed' | 'worse',
  result: VerificationResult,
): SeatOutcome {
  const closer = result.rmsBeforeDb - result.rmsAfterDb
  if (phase === 'worse') {
    return {
      pill: 'Fail',
      tone: 'danger',
      title: 'The check measured worse',
      body: `At your seat it is ${(-closer).toFixed(1)} dB further from the target than before correction.`,
    }
  }
  if (phase === 'verified') {
    return {
      pill: 'Verified',
      tone: 'live',
      title: `${result.rmsAfterDb.toFixed(1)} dB from target at your seat`,
      body: 'Measured at the seat with the saved filter on.',
    }
  }
  if (phase === 'marginal') {
    return {
      pill: 'Marginal',
      tone: 'warning',
      title: 'A small improvement',
      body:
        closer < 0.05
          ? 'At your seat the saved filter measured about the same as before. Check the mic position and room.'
          : `At your seat the saved filter is ${closer.toFixed(1)} dB closer to the target.`,
    }
  }
  return {
    pill: 'Fail',
    tone: 'danger',
    title: 'No clear improvement',
    body:
      closer < 0.05
        ? 'At your seat the saved filter measured about the same as before. Check the mic position and room.'
        : `At your seat the saved filter is ${closer.toFixed(1)} dB closer to the target.`,
  }
}
