import type { CaptureRestoreResult } from '../capturePersistence'
import type { SurveyCapture } from '../survey'

/** Browser mock of the desktop capture store: recordings kept in localStorage. */
const KEY = 'neutrafi.survey.recordings.v1'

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

/** Command name to mock handler, merged into the browser mock's dispatch. */
export const captureCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  capture_restore_survey: (args): CaptureRestoreResult => ({
    restored: readMock()[String(args.surveyId)] ?? [],
    failures: [],
  }),
  room_release_survey: (args) => {
    const all = readMock()
    delete all[String(args.surveyId)]
    writeMock(all)
  },
  capture_storage_usage: ({ surveyId }) => {
    const kept = surveyId ? JSON.stringify(readMock()[String(surveyId)]) : localStorage.getItem(KEY)
    return new TextEncoder().encode(kept ?? '').length
  },
  capture_storage_clear: () => localStorage.removeItem(KEY),
}
