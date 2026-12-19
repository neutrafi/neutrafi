import type {
  RemoteDevice,
  RemoteSurveyPoint,
  RemoteSurveySnapshot,
  RemoteSurveySweep,
} from '../../types'

export const MOCK_REMOTE_PIN =
  'sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08'
export const MOCK_REMOTE_TOKEN = 'mock_pairing_token_0000000000000000000000000'
// Browser preview simulates config.toml with localStorage so reloads keep it.
export const MOCK_CONFIG_KEY = 'neutrafi.mock.config.v1'

const MOCK_SURVEY_POSITIONS: ReadonlyArray<{ xM: number; yM: number; note: string }> = [
  { xM: 3.0, yM: 2.76, note: 'Seat centre' },
  { xM: 2.05, yM: 2.52, note: 'Left of seat' },
  { xM: 3.92, yM: 2.58, note: 'Right of seat' },
  { xM: 2.32, yM: 2.16, note: 'Front left' },
  { xM: 3.62, yM: 2.1, note: 'Front right' },
  { xM: 2.2, yM: 3.4, note: 'Back left' },
  { xM: 3.8, yM: 3.42, note: 'Back right' },
  { xM: 3.0, yM: 1.72, note: 'Front centre' },
  { xM: 3.0, yM: 3.5, note: 'Back centre' },
  { xM: 1.55, yM: 2.95, note: 'Far left' },
  { xM: 4.5, yM: 2.98, note: 'Far right' },
  { xM: 2.4, yM: 1.35, note: 'Front far left' },
  { xM: 3.6, yM: 1.35, note: 'Front far right' },
  { xM: 2.4, yM: 3.9, note: 'Rear far left' },
  { xM: 3.6, yM: 3.9, note: 'Rear far right' },
]

export const MOCK_SURVEY_SWEEP: RemoteSurveySweep = {
  startHz: 20,
  endHz: 20000,
  durationS: 4,
  fadeS: 0.01,
  sampleRateHz: 48000,
  tailMs: 1000,
}

function makeSurveyPoints(count: number): RemoteSurveyPoint[] {
  return MOCK_SURVEY_POSITIONS.slice(0, Math.min(15, Math.max(3, count))).map(
    (position, index) => ({
      id: `pt_${String(index + 1).padStart(3, '0')}`,
      label: String(index + 1),
      xM: position.xM,
      yM: position.yM,
      note: position.note,
      status: index === 0 ? 'current' : 'pending',
      captured: false,
      phase: index === 0 ? 'ready' : 'pending',
    }),
  )
}

export function surveySnapshot(name: string, count: number): RemoteSurveySnapshot {
  const points = makeSurveyPoints(count)
  return {
    surveyId: `srv_browser_${Date.now().toString(36)}`,
    name,
    pointIndex: 1,
    pointCount: points.length,
    phoneJoined: false,
    completed: false,
    startedAtMs: Date.now(),
    sweep: { ...MOCK_SURVEY_SWEEP },
    points,
    captures: [],
  }
}

export function seedRemoteDevices(): RemoteDevice[] {
  return [
    {
      id: 'dev_preview',
      label: 'Studio iPhone',
      pairedAt: '2026-11-18T10:00:00Z',
      lastSeenAt: '2026-11-18T10:05:00Z',
      connected: false,
    },
  ]
}
