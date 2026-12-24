import { call } from './api'
import type { SurveyCapture } from './survey'
import { removeRefineRecord, removeRoomProfile } from './survey/storage'

export interface CaptureRestoreResult {
  restored: SurveyCapture[]
  failures: Array<{ position: string; channel: string; reason: string }>
}

export async function restoreSurvey(surveyId: string): Promise<CaptureRestoreResult> {
  return call<CaptureRestoreResult>('capture_restore_survey', { surveyId })
}

export async function deleteSurvey(surveyId: string): Promise<void> {
  await call('room_release_survey', { surveyId })
}

/** Forget a deleted profile's room and refine record, and free the captures it kept. */
export async function releaseRefine(profileId: string): Promise<void> {
  removeRoomProfile(profileId)
  const record = removeRefineRecord(profileId)
  if (record) await deleteSurvey(record.draft.id)
}

/** Bytes the saved recordings use: those of `surveyId` (0 once they are deleted), or all of them. */
export async function storageUsage(surveyId?: string): Promise<number> {
  return call<number>('capture_storage_usage', { surveyId })
}

export async function clearStorage(): Promise<void> {
  await call('capture_storage_clear')
}
