import { invoke } from '@tauri-apps/api/core'
import { isTauri } from './api'
import type { SurveyCapture } from './survey'
import { removeRefineRecord } from './survey/storage'

const KEY = 'neutrafi.survey.recordings.v1'
export interface CaptureRestoreResult {
  restored: SurveyCapture[]
  failures: Array<{ position: string; channel: string; reason: string }>
}

type Recordings = Record<string, SurveyCapture[]>
function readMock(): Recordings {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? '{}') as Recordings
  } catch {
    return {}
  }
}
function writeMock(value: Recordings) {
  localStorage.setItem(KEY, JSON.stringify(value))
}
export function saveMockCapture(surveyId: string, capture: SurveyCapture) {
  const all = readMock()
  all[surveyId] = [
    ...(all[surveyId] ?? []).filter((item) => item.handle !== capture.handle),
    capture,
  ]
  writeMock(all)
}
export async function restoreSurvey(surveyId: string): Promise<CaptureRestoreResult> {
  if (isTauri) return invoke<CaptureRestoreResult>('capture_restore_survey', { surveyId })
  return { restored: readMock()[surveyId] ?? [], failures: [] }
}
export async function deleteSurvey(surveyId: string): Promise<void> {
  if (isTauri) {
    await invoke('room_release_survey', { surveyId })
    return
  }
  const all = readMock()
  delete all[surveyId]
  writeMock(all)
}
/** Forget a deleted profile's refine record and free the captures it kept. */
export async function releaseRefine(profileId: string): Promise<void> {
  const record = removeRefineRecord(profileId)
  if (record) await deleteSurvey(record.draft.id)
}
export async function storageUsage(): Promise<number> {
  if (isTauri) return invoke<number>('capture_storage_usage')
  return new TextEncoder().encode(localStorage.getItem(KEY) ?? '').length
}
export async function clearStorage(): Promise<void> {
  if (isTauri) {
    await invoke('capture_storage_clear')
    return
  }
  localStorage.removeItem(KEY)
}
