import { mockState } from './mockState'
import { emitMockRemoteStatus } from './mockEvents'
import type { PhoneCaptureRequest } from '../api'
import type { MeasureCapture, MeasureDone } from '../measureApi'
import type {
  RemoteDevice,
  RemotePairing,
  RemoteStatus,
  RemoteSurveyCapture,
  RemoteSurveyResume,
  RemoteSurveyStatus,
} from '../../types'
import { mockError } from './index'
import {
  MOCK_REMOTE_PIN,
  MOCK_REMOTE_TOKEN,
  MOCK_SURVEY_SWEEP,
  surveySnapshot,
} from './mockFixtures'
import { clone } from './mockParse'

export function remoteSurveyStatus(): RemoteSurveyStatus {
  return {
    active: mockState.remoteSurvey !== null,
    phoneConnected: mockState.remoteSurvey?.phoneJoined ?? false,
    survey: mockState.remoteSurvey ? clone(mockState.remoteSurvey) : undefined,
    pairing: currentRemotePairing() ?? undefined,
    remote: remoteStatus(),
  }
}

export function startRemoteSurvey(
  name = 'Phone measurement',
  pointCount = 9,
  draftId?: string,
): RemoteSurveyStatus {
  if (!mockState.remoteOn)
    mockError('remote.disabled', 'Turn on Remote before starting a phone measurement.')
  if (!mockState.remoteSurvey) mockState.remoteSurvey = surveySnapshot(name, pointCount)
  if (draftId) mockState.mockSavedDraftId = draftId
  return remoteSurveyStatus()
}

/**
 * Reattach the saved phone measurement, as the desktop does after a restart. The
 * first position is restored as captured; the phone is still to reconnect.
 */
export function resumeRemoteSurvey(draftId: string): RemoteSurveyResume {
  if (mockState.remoteSurvey && mockState.mockSavedDraftId === draftId) {
    return {
      status: remoteSurveyStatus(),
      restoredPositions: mockState.remoteSurvey.captures.length,
      restoreFailures: [],
    }
  }
  if (!mockState.mockSavedDraftId || mockState.mockSavedDraftId !== draftId) {
    mockError(
      'remote.survey.link_unknown',
      'No phone pairing was saved for this measurement on this desktop. Pair a phone in Remote first.',
    )
  }
  if (!mockState.remoteOn) mockError('remote.disabled', 'Turn on Remote to reconnect your phone.')
  if (mockState.mockLinkExpired) {
    mockError(
      'remote.survey.link_expired',
      "This survey's phone pairing expired after 30 days. Pair the phone again from the calibration survey.",
    )
  }
  if (mockState.remoteSurvey)
    mockError('remote.survey.active', 'A room measurement is already active.')
  const survey = surveySnapshot('Phone measurement', 9)
  survey.surveyId = `srv_resumed_${survey.pointCount}`
  survey.resumed = true
  survey.joinRejection = null
  const first = survey.points[0]
  first.captured = true
  first.status = 'captured'
  first.phase = 'captured'
  first.capture = restoredCapture(first.id, survey.surveyId)
  survey.captures = [first.capture]
  survey.points[1].status = 'current'
  survey.points[1].phase = 'ready'
  survey.pointIndex = 2
  mockState.remoteSurvey = survey
  return {
    status: remoteSurveyStatus(),
    restoredPositions: 1,
    restoreFailures: [],
  }
}

function restoredCapture(pointId: string, surveyId: string): RemoteSurveyCapture {
  return {
    pointId,
    sampleCount: MOCK_SURVEY_SWEEP.durationS * 48000,
    sha256: '0'.repeat(64),
    snrDb: 42,
    directDelaySamples: 168,
    irPath: `room/${surveyId}/ir/${pointId}.wav`,
    irSha256: '1'.repeat(64),
    analysisId: 'analysis-browser-survey',
    driftPpm: 12,
    driftMs: 0.05,
    warning: undefined,
    playbackStartHostTimeNs: 42_000_000,
    capturedAtMs: Date.now(),
  }
}

export function stopRemoteSurvey(): RemoteSurveyStatus {
  mockState.remoteSurvey = null
  return remoteSurveyStatus()
}

/** Browser-mock only: the phone reconnects to a resumed survey. */
export function simulateRemotePhoneReconnect(): void {
  if (!mockState.remoteSurvey) return
  mockState.remoteSurvey.phoneJoined = true
  mockState.remoteSurvey.joinRejection = null
  emitMockRemoteStatus()
}

/** Browser-mock only: the desktop refuses the reconnecting phone, with a reason. */
export function simulateRemotePhoneRejected(reason: string): void {
  if (!mockState.remoteSurvey) return
  mockState.remoteSurvey.phoneJoined = false
  mockState.remoteSurvey.joinRejection = reason
  emitMockRemoteStatus()
}

/** Browser-mock only: make the saved phone link look older than thirty days. */
export function simulateRemoteLinkExpired(expired: boolean): void {
  mockState.mockLinkExpired = expired
}

/** Browser-mock only: the joined phone drops off the network. */
export function simulateRemotePhoneLeave(): void {
  if (!mockState.remoteSurvey) return
  mockState.remoteSurvey.phoneJoined = false
  mockState.mockPhoneCaptureRun += 1
  emitMockRemoteStatus()
}

/**
 * The phone records one spot for the desktop, as remote_survey_capture does:
 * a stored capture in the `measure://done` shape, without takes.
 */
export async function phoneCapture(request: PhoneCaptureRequest): Promise<MeasureDone> {
  if (!mockState.remoteSurvey?.phoneJoined) {
    mockError(
      'remote.capture.no_phone',
      'No phone is connected to this measurement. Open Calibrate on the phone and join.',
    )
  }
  const run = ++mockState.mockPhoneCaptureRun
  await new Promise((resolve) => setTimeout(resolve, 250))
  if (run !== mockState.mockPhoneCaptureRun) {
    if (!mockState.remoteSurvey?.phoneJoined) {
      mockError('remote.capture.phone_left', 'The phone left before it sent the recording.')
    }
    mockError('measure.cancelled', 'Measurement cancelled. Nothing was saved for this spot.')
  }
  const levelDb = request.channel === 'right' ? -26.2 : -24.4
  const capture: MeasureCapture = {
    handle: `${request.draftId}/${request.pointId}/${request.channel}`,
    surveyId: request.draftId,
    pointId: request.pointId,
    channel: request.channel,
    label: request.label,
    sampleRate: 48_000,
    samples: 21_601,
    peakDb: levelDb + 10,
    levelDb,
    snrDb: 38,
    rt60S: 0.34,
    // A phone has its own clock, so it cannot time the sound.
    directDelayMs: null,
    clipped: false,
    driftPpm: 12,
    driftWarning: null,
    preview: [20, 50, 100, 200, 500, 1_000, 2_000, 5_000, 10_000, 20_000].map((hz, index) => ({
      hz,
      db: Math.sin(index + (request.channel === 'right' ? 1 : 0)) * 4,
    })),
  }
  return {
    jobId: `phone-${capture.handle}`,
    sampleRate: 48_000,
    takes: [],
    capture,
    driftPpm: 12,
    driftSamples: 2.9,
    driftSpanSeconds: null,
    noiseFloorDbfs: null,
    peakDbfs: levelDb + 10,
    clipped: false,
    tooQuiet: false,
    warnings: [],
    bandSnr: { lowDb: 28, midDb: 34, highDb: 30, passes: true, bassFails: false },
  }
}

/** Browser-mock only: a new phone sends the right code, so the desktop asks to allow it. */
export function simulateRemotePhoneCode(): void {
  mockState.remotePairing = null
  mockState.remoteQuestion = { id: Date.now(), phoneName: 'Pixel 8', number: '204871' }
  emitMockRemoteStatus()
}

/** The phone in the preview always shows the same number. It connects, and joins a survey, at once. */
export function answerRemotePairing(id: number, allow: boolean): void {
  if (mockState.remoteQuestion?.id !== id) return
  mockState.remoteQuestion = null
  if (allow && mockState.remoteSurvey) mockState.remoteSurvey.phoneJoined = true
  else if (allow) {
    const now = new Date().toISOString()
    mockState.remoteDevices.push({
      id: `dev_${id}`,
      label: 'Pixel 8',
      pairedAt: now,
      lastSeenAt: now,
      connected: true,
    })
  }
  emitMockRemoteStatus()
}

/** Browser-mock only: a paired phone joins the active survey. */
export function simulateRemotePhoneJoin(): void {
  if (!mockState.remoteSurvey) return
  mockState.remoteSurvey.phoneJoined = true
  emitMockRemoteStatus()
}

function currentRemotePairing(): RemotePairing | null {
  if (mockState.remotePairing && mockState.remotePairing.expiresAtMs <= Date.now())
    mockState.remotePairing = null
  return mockState.remotePairing
}

/** Paired devices holding an open connection. The preview phone is "connected"
 *  while the simulated survey join is active, a phone that was allowed always. */
export function liveDeviceIds(): string[] {
  if (!mockState.remoteOn) return []
  return mockState.remoteDevices
    .filter((device) => device.connected || mockState.remoteSurvey?.phoneJoined)
    .map((device) => device.id)
}

export function remoteDeviceRows(): RemoteDevice[] {
  const live = liveDeviceIds()
  return clone(mockState.remoteDevices).map((device) => ({
    ...device,
    connected: live.includes(device.id),
  }))
}

export function remoteStatus(): RemoteStatus {
  if (!mockState.remoteOn) {
    return {
      enabled: false,
      running: false,
      desktopName: 'Studio Mac',
      mdns: false,
      connectedPhones: 0,
      connectedDeviceIds: [],
      ...(mockState.remoteError ? { error: mockState.remoteError } : {}),
    }
  }
  const live = liveDeviceIds()
  return {
    enabled: true,
    running: true,
    desktopName: 'Studio Mac',
    pin: MOCK_REMOTE_PIN,
    port: 47931,
    host: '192.168.1.24',
    path: '/v1',
    mdns: true,
    pairing: currentRemotePairing() ?? undefined,
    pairingQuestion: clone(mockState.remoteQuestion),
    connectedPhones: live.length,
    connectedDeviceIds: live,
  }
}

export function startRemotePairing(): RemotePairing {
  if (!mockState.remoteOn) mockError('remote.disabled', 'Turn on Remote before pairing a phone.')
  const expiresAtMs = Date.now() + 120_000
  const uri =
    `neutrafi://pair?v=1&host=192.168.1.24&port=47931` +
    `&fp=${encodeURIComponent(MOCK_REMOTE_PIN)}&token=${MOCK_REMOTE_TOKEN}` +
    `&name=Studio%20Mac`
  mockState.remotePairing = { code: '428137', uri, expiresAtMs, expiresInSec: 120 }
  return mockState.remotePairing
}
