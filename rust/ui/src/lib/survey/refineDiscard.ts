import { call } from '@/lib/api'
import { pointChannelDone } from './selectors'
import type { SurveyCapture, SurveyDraft } from './types'

/**
 * Discarding a refine frees the recordings it added: those the saved record
 * does not already hold. The record's own recordings stay on the desktop.
 */
export function releaseAddedSpots(
  surveyId: string,
  captures: Map<string, SurveyCapture>,
  recorded: SurveyDraft | null | undefined,
): void {
  const kept = recorded?.points ?? []
  const handles = [...captures.values()]
    .filter((c) => !kept.some((p) => p.id === c.pointId && pointChannelDone(p, c.channel)))
    .map((c) => c.handle)
  if (handles.length > 0) {
    void call('capture_release_handles', { surveyId, handles }).catch(() => undefined)
  }
}
