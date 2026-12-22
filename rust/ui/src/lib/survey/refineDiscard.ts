import { call } from '@/lib/api'
import { pointChannelDone } from './selectors'
import type { SurveyCapture, SurveyChannel, SurveyDraft } from './types'

const CHANNELS: SurveyChannel[] = ['left', 'right', 'both']

/**
 * Delete recordings from the desktop. One that stays there comes back as a
 * measured spot when the survey is opened again.
 */
export function releaseRecordings(surveyId: string, handles: string[]): void {
  if (handles.length === 0) return
  void call('capture_release_handles', { surveyId, handles }).catch(() => undefined)
}

/**
 * Free the recordings a refine added: those the saved record does not already
 * hold. The record's own recordings stay on the desktop.
 */
export function releaseAddedSpots(
  surveyId: string,
  captures: Pick<SurveyCapture, 'handle' | 'pointId' | 'channel'>[],
  recorded: SurveyDraft | null | undefined,
): void {
  const kept = recorded?.points ?? []
  const added = captures.filter(
    (c) => !kept.some((p) => p.id === c.pointId && pointChannelDone(p, c.channel)),
  )
  releaseRecordings(
    surveyId,
    added.map((c) => c.handle),
  )
}

/** Delete what was recorded at one spot, except what a refine's saved record holds. */
export function releaseSpot(
  surveyId: string,
  pointId: string,
  recorded?: SurveyDraft | null,
): void {
  releaseAddedSpots(
    surveyId,
    CHANNELS.map((channel) => ({ handle: `${surveyId}/${pointId}/${channel}`, pointId, channel })),
    recorded,
  )
}
