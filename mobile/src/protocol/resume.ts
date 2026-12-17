/**
 * Resume helpers for a phone that reconnects to a desktop survey (protocol §8.5).
 *
 * The desktop sends a `resume` hint in `auth_ok`. These pure functions decide
 * what the phone shows and which positions it may record, so a restored
 * position is never recorded twice.
 */
import type { SurveyResume } from './types'

/** Point ids the desktop has already stored. */
export function restoredPointIds(resume: SurveyResume | null | undefined): ReadonlySet<string> {
  return new Set(resume?.capturedPointIds ?? [])
}

/** Whether the phone may record `pointId`. Restored positions are skipped. */
export function shouldRecordPoint(
  resume: SurveyResume | null | undefined,
  pointId: string,
): boolean {
  return !restoredPointIds(resume).has(pointId)
}

/** Copy shown when the phone reconnects to a saved survey, or null when there is none. */
export function resumeNotice(resume: SurveyResume | null | undefined): string | null {
  if (!resume) return null
  const line = `Continuing at position ${resume.pointIndex} of ${resume.pointCount}`
  return resume.active === true ? line : `${line}. Waiting for the desktop to resume this survey.`
}
