/**
 * In-process mock desktop for NFRP v1.
 *
 * The whole app runs without a real desktop: this server produces the same
 * `hello_ack` → `auth_ok` → `state` handshake, accepts control commands,
 * runs a nine-point survey and returns `position_guidance`, `capture_request`
 * and `capture_result` events. It never touches a network or a microphone.
 */
import { checkNumber, PairingStoppedError } from './codePairing'
import { parseMessage } from './messages'
import type { PairOptions } from './session'
import type {
  CaptureRequest,
  CaptureResult,
  CaptureUpload,
  ClientMessage,
  ErrorCode,
  MapPoint,
  Message,
  PositionGuidance,
  ServerEvent,
  State,
  SurveyEndReason,
} from './types'
import { PROTOCOL_NAME, PROTOCOL_VERSION } from './types'

const SURVEY_ID = 'srv_room01'
const POINT_COUNT = 9
const START_POINT = 3

const POINT_POSITIONS: Array<{ xM: number; yM: number }> = [
  { xM: 2.1, yM: 1.55 },
  { xM: 3.0, yM: 1.55 },
  { xM: 3.9, yM: 1.55 },
  { xM: 4.3, yM: 2.1 },
  { xM: 3.9, yM: 2.65 },
  { xM: 3.0, yM: 2.65 },
  { xM: 2.1, yM: 2.65 },
  { xM: 1.7, yM: 2.1 },
  { xM: 3.0, yM: 3.3 },
]

const GUIDANCE_BY_DIRECTION = ['forward', 'right', 'back', 'left']

export const MOCK_DESKTOP_NAME = 'Demo desktop'
export const MOCK_SESSION_TOKEN = 'st_mock_session_token_0000000000000000'
export const MOCK_PAIRING_TOKEN = 'pt_mock_pairing_token_0000000000000000'

/** The demo has no certificate and no secret, so its check number is always the same. */
const DEMO_NUMBER = checkNumber(`sha256:${'d0'.repeat(32)}`, 'a1'.repeat(32), 'b2'.repeat(32))

/** The profile of an output that has no correction. */
const FLAT_ID = 'flat'

type Listener = (message: ServerEvent) => void

export class MockServer {
  private listener: Listener | null = null
  private nextId = 0
  private pointIndex = START_POINT
  private joinedSurvey = false
  private lastReadyPointId: string | null = null
  /** Each output has its own profile; a new output starts flat. */
  private readonly profileOf = new Map([
    ['mock:main-output', 'prf_studio'],
    ['mock:headphones', 'prf_hd600'],
  ])
  private state: State = {
    seq: 0,
    volume: 68,
    mute: false,
    neutrafiEnabled: true,
    bypassed: false,
    processing: true,
    plays: 'Studio room',
    activeProfileId: 'prf_studio',
    profiles: [
      { id: 'prf_studio', name: 'Studio room', kind: 'speaker', correctionEnabled: true },
      { id: 'prf_hd600', name: 'HD 600 (imported)', kind: 'headphone', correctionEnabled: false },
      { id: FLAT_ID, name: 'Flat', kind: 'none', correctionEnabled: false },
    ],
    output: {
      deviceId: 'mock:main-output',
      name: 'Main Output',
      sampleRateHz: 48000,
      channels: 2,
    },
    outputs: [
      {
        deviceId: 'mock:main-output',
        name: 'Main Output',
        sampleRateHz: 48000,
        channels: 2,
      },
      {
        deviceId: 'mock:headphones',
        name: 'Headphones',
        sampleRateHz: 44100,
        channels: 2,
      },
      {
        deviceId: 'mock:desk-speakers',
        name: 'Desk Speakers',
        sampleRateHz: 48000,
        channels: 2,
      },
    ],
    headroomDb: -4.5,
    updatedAt: new Date().toISOString(),
  }

  onMessage(listener: Listener): () => void {
    this.listener = listener
    return () => {
      if (this.listener === listener) this.listener = null
    }
  }

  /** Last point the phone announced as recording, for tests and diagnostics. */
  get lastReady(): string | null {
    return this.lastReadyPointId
  }

  getSnapshot(): State {
    return {
      ...this.state,
      profiles: this.state.profiles.map((profile) => ({ ...profile })),
      output: this.state.output ? { ...this.state.output } : undefined,
      outputs: this.state.outputs?.map((output) => ({ ...output })),
      survey: this.state.survey ? { ...this.state.survey } : undefined,
    }
  }

  /** Simulate the pairing + auth handshake. A code asks for the check number first (§6.1). */
  async connect(options: Pick<PairOptions, 'demo' | 'code' | 'confirmNumber'> = {}): Promise<void> {
    await Promise.resolve()
    this.emit(
      this.event('hello_ack', {
        serverName: MOCK_DESKTOP_NAME,
        desktopName: MOCK_DESKTOP_NAME,
        protocolVersion: PROTOCOL_VERSION,
        authMethods: ['pairing_token', 'pairing_code', 'session_token'],
        capabilities: ['control', 'survey_mic', 'switch_output'],
      }),
    )
    if (options.code && !(await options.confirmNumber?.(DEMO_NUMBER))) {
      throw new PairingStoppedError('numbers_differ')
    }
    this.emit(
      this.event('auth_ok', {
        sessionToken: MOCK_SESSION_TOKEN,
        pairingToken: MOCK_PAIRING_TOKEN,
        expiresInSec: 600,
        desktop: { name: MOCK_DESKTOP_NAME, appVersion: '2.4.0-mock' },
        capabilities: ['control', 'survey_mic', 'switch_output'],
        resume: {
          surveyId: SURVEY_ID,
          pointIndex: START_POINT,
          pointCount: POINT_COUNT,
          capturedPointIds: [],
          active: true,
        },
      }),
    )
    this.emit(this.event('state', this.snapshot()))
  }

  disconnect(): void {
    this.joinedSurvey = false
    this.state = { ...this.state, survey: undefined }
  }

  /** Feed a client message. Throws only for programmer errors. */
  send(input: Message | string): void {
    const message =
      typeof input === 'string'
        ? parseMessage(input)
        : parseMessage(JSON.parse(JSON.stringify(input)))
    if (message.protocol !== PROTOCOL_NAME || message.version !== PROTOCOL_VERSION) {
      this.error(
        message.id,
        'unsupported_version',
        'Neutrafi Remote supports protocol version 1.',
        false,
      )
      return
    }
    switch (message.type) {
      case 'hello':
      case 'auth':
        // `connect()` already completed the mock handshake.
        return
      case 'set_volume':
        this.state.volume = Math.min(100, Math.max(0, message.payload.volume))
        this.ack(message)
        this.publishState()
        return
      case 'set_mute':
        this.state.mute = message.payload.mute
        this.ack(message)
        this.publishState()
        return
      case 'set_neutrafi':
        this.state.neutrafiEnabled = message.payload.enabled
        this.ack(message)
        this.publishState()
        return
      case 'bypass_hold':
        // Hold-to-bypass never turns Neutrafi off.
        this.state.bypassed = this.state.neutrafiEnabled
        this.ack(message)
        this.publishState()
        return
      case 'bypass_release':
        this.state.bypassed = false
        this.ack(message)
        this.publishState()
        return
      case 'switch_profile': {
        const profile = this.state.profiles.find((item) => item.id === message.payload.profileId)
        if (!profile) {
          this.error(
            message.id,
            'not_available',
            'That profile is no longer on this desktop.',
            true,
          )
          return
        }
        this.state.activeProfileId = profile.id
        if (this.state.output) this.profileOf.set(this.state.output.deviceId, profile.id)
        this.ack(message)
        this.publishState()
        return
      }
      case 'switch_output': {
        const output = this.state.outputs?.find(
          (item) => item.deviceId === message.payload.deviceId,
        )
        if (!output) {
          this.error(message.id, 'not_available', 'That output is no longer on this desktop.', true)
          return
        }
        this.state.output = { ...output }
        this.state.activeProfileId = this.profileOf.get(output.deviceId) ?? FLAT_ID
        this.ack(message)
        this.publishState()
        return
      }
      case 'capture_ready':
        this.receiveCaptureReady(message)
        return
      case 'survey_join':
        this.joinSurvey(message)
        return
      case 'capture_upload':
        this.receiveCapture(message)
        return
      default:
        this.error(
          message.id,
          'unknown_message',
          'That message is not supported in protocol v1.',
          false,
        )
    }
  }

  /** Demo trigger used by the app's Capture button (the desktop normally sends this). */
  requestCapture(): void {
    if (!this.joinedSurvey) return
    this.emit(this.event('capture_request', this.captureRequest()))
  }

  nextPoint(): void {
    if (!this.joinedSurvey) return
    if (this.pointIndex >= POINT_COUNT) {
      this.finishSurvey('completed')
      return
    }
    this.pointIndex += 1
    this.publishState()
    this.emitGuidanceAndRequest()
  }

  redoPoint(): void {
    if (!this.joinedSurvey) return
    this.emitGuidanceAndRequest()
  }

  endSurvey(reason: SurveyEndReason = 'desktop_ended'): void {
    this.finishSurvey(reason)
  }

  private joinSurvey(message: ClientMessage): void {
    if (message.type !== 'survey_join') return
    this.joinedSurvey = true
    this.pointIndex = START_POINT
    this.state.survey = {
      surveyId: SURVEY_ID,
      pointIndex: this.pointIndex,
      pointCount: POINT_COUNT,
      role: 'phone_mic',
    }
    this.ack(message)
    this.publishState()
    this.emitGuidanceAndRequest()
  }

  private receiveCaptureReady(message: ClientMessage): void {
    if (message.type !== 'capture_ready') return
    if (!this.joinedSurvey) {
      this.error(message.id, 'survey_not_active', 'Join a survey before starting a capture.', false)
      return
    }
    this.lastReadyPointId = message.payload.pointId
    this.ack(message)
  }

  private receiveCapture(message: ClientMessage): void {
    if (message.type !== 'capture_upload') return
    const upload: CaptureUpload = message.payload
    if (upload.sampleCount <= 0 || !/^[0-9a-f]{64}$/.test(upload.sha256)) {
      this.error(message.id, 'invalid_argument', 'The capture chunk was malformed.', false)
      return
    }
    this.ack(message)
    if (!upload.final) return
    if (!this.joinedSurvey) {
      this.error(
        message.id,
        'survey_not_active',
        'The survey ended before the capture arrived.',
        false,
      )
      return
    }
    this.emit(this.event('capture_result', this.captureResult(upload.pointId)))
  }

  private emitGuidanceAndRequest(): void {
    this.emit(this.event('position_guidance', this.guidance()))
    this.emit(this.event('capture_request', this.captureRequest()))
  }

  private guidance(): PositionGuidance {
    const current = POINT_POSITIONS[this.pointIndex - 1]
    const next = POINT_POSITIONS[Math.min(this.pointIndex, POINT_POSITIONS.length - 1)]
    const dx = next.xM - current.xM
    const dy = next.yM - current.yM
    const distanceM = Math.sqrt(dx * dx + dy * dy)
    const rawAngle = (Math.atan2(dx, -dy) * 180) / Math.PI
    const directionDeg = (rawAngle + 360) % 360
    const cardinal = GUIDANCE_BY_DIRECTION[Math.round(directionDeg / 90) % 4]
    const points: MapPoint[] = POINT_POSITIONS.map((position, index) => ({
      id: pointId(index + 1),
      label: String(index + 1),
      xM: position.xM,
      yM: position.yM,
      status:
        index + 1 < this.pointIndex
          ? 'captured'
          : index + 1 === this.pointIndex
            ? 'current'
            : 'pending',
      uncertaintyRadiusM: index + 1 <= this.pointIndex ? 0.12 : undefined,
    }))
    return {
      surveyId: SURVEY_ID,
      pointIndex: this.pointIndex,
      pointCount: POINT_COUNT,
      nextPoint: points[this.pointIndex - 1],
      map: {
        widthM: 6,
        heightM: 4,
        speakers: [
          { id: 'spk_l', label: 'L', xM: 1.1, yM: 0.7 },
          { id: 'spk_r', label: 'R', xM: 4.9, yM: 0.7 },
        ],
        seat: { xM: 3, yM: 2.9 },
        points,
      },
      uncertainty: { radiusM: 0.12, improvedPct: 12 },
      guidance: {
        action: this.pointIndex >= POINT_COUNT ? 'done' : 'move',
        directionDeg,
        distanceM,
        text:
          this.pointIndex >= POINT_COUNT
            ? 'Last point: hold still'
            : `Move ${Math.max(10, Math.round(distanceM * 100))} cm ${cardinal}`,
      },
      level: { dbfs: -18, snrDb: 42, clipping: false },
    }
  }

  private captureRequest(): CaptureRequest {
    return {
      surveyId: SURVEY_ID,
      pointId: pointId(this.pointIndex),
      durationMs: 7000,
      sampleRateHz: 48000,
      channels: 1,
      encoding: 'f32le',
      maxChunkBytes: 65536,
    }
  }

  private captureResult(pointIdValue: string): CaptureResult {
    return {
      surveyId: SURVEY_ID,
      pointId: pointIdValue,
      accepted: true,
      metrics: { snrDb: 42, driftMs: 0.6, driftPpm: 15, positionUncertaintyM: 0.04 },
      uncertainty: { beforeRadiusM: 0.12, afterRadiusM: 0.04, improvedPct: 12 },
      responsePreview: [
        { frequencyHz: 100, splDb: -2.1 },
        { frequencyHz: 1000, splDb: 0.4 },
        { frequencyHz: 10000, splDb: 1.2 },
      ],
    }
  }

  private finishSurvey(reason: SurveyEndReason): void {
    this.emit(this.event('survey_ended', { surveyId: SURVEY_ID, reason }))
    this.joinedSurvey = false
    this.state = { ...this.state, survey: undefined }
    this.publishState()
  }

  private ack(message: ClientMessage): void {
    this.emit(
      this.event('ack', {
        replyTo: message.id,
        requestType: message.type,
        ok: true,
      }),
    )
  }

  private error(replyTo: string, code: ErrorCode, message: string, retryable: boolean): void {
    this.emit(
      this.event('error', {
        code,
        message,
        retryable,
        replyTo,
      }),
    )
  }

  private snapshot(): State {
    const active = this.state.profiles.find((profile) => profile.id === this.state.activeProfileId)
    const corrects = this.state.neutrafiEnabled && !this.state.bypassed
    const name = active && active.kind !== 'none' ? active.name : 'Nothing to change'
    return {
      ...this.state,
      plays: corrects ? name : 'Original sound',
      profiles: this.state.profiles.map((profile) => ({ ...profile })),
      output: this.state.output ? { ...this.state.output } : undefined,
      outputs: this.state.outputs?.map((output) => ({ ...output })),
      survey: this.state.survey ? { ...this.state.survey } : undefined,
    }
  }

  private publishState(): void {
    this.state.seq += 1
    this.state.updatedAt = new Date().toISOString()
    this.emit(this.event('state', this.snapshot()))
  }

  private event<T extends ServerEvent['type']>(
    type: T,
    payload: Extract<ServerEvent, { type: T }>['payload'],
  ): ServerEvent {
    return {
      protocol: PROTOCOL_NAME,
      version: PROTOCOL_VERSION,
      id: `s-${++this.nextId}`,
      type,
      payload,
    } as unknown as ServerEvent
  }

  private emit(message: ServerEvent): void {
    this.listener?.(message)
  }
}

function pointId(index: number): string {
  return `pt_${String(index).padStart(3, '0')}`
}
