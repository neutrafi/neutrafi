/**
 * Neutrafi Remote Protocol v1 — typed messages.
 *
 * These types mirror `docs/protocol/schema.json` exactly. The companion is a
 * separate MIT/Apache-2.0 client; see `NOTICE`. No GPL desktop code is linked
 * or copied here.
 */

export const PROTOCOL_NAME = 'neutrafi.remote' as const
export const PROTOCOL_VERSION = 1 as const
export const CAPTURE_SAMPLE_RATE_HZ = 48_000

type ProtocolVersion = typeof PROTOCOL_VERSION
export type Platform = 'ios' | 'android' | 'other'
export type Capability =
  | 'control'
  | 'survey_mic'
  | 'remote_actions'
  | 'mic_stream'
  | 'motion'
  | 'switch_output'
  | 'phone_log'
export type AuthMethod = 'pairing_token' | 'pairing_code' | 'session_token'
type ProfileKind = 'speaker' | 'headphone' | 'none'
type PointStatus = 'pending' | 'current' | 'captured'
type GuidanceAction = 'move' | 'hold' | 'wait' | 'done'
export type SurveyEndReason = 'completed' | 'cancelled' | 'desktop_ended'
type SurveyRole = 'phone_mic'
type SampleEncoding = 'f32le'
export type ErrorCode =
  | 'unsupported_version'
  | 'not_authenticated'
  | 'pairing_invalid'
  | 'pairing_expired'
  | 'rate_limited'
  | 'unknown_message'
  | 'invalid_argument'
  | 'not_available'
  | 'permission_denied'
  | 'survey_not_active'
  | 'capture_rejected'
  | 'message_too_large'
  | 'internal'
  | 'stale_view'

export interface Hello {
  clientName: string
  clientVersion: string
  platform: Platform
  capabilities: Capability[]
}

export interface HelloAck {
  serverName: string
  desktopName: string
  protocolVersion: ProtocolVersion
  authMethods: AuthMethod[]
  capabilities: Capability[]
}

export interface Auth {
  method: AuthMethod
  token?: string
  code?: string
  deviceName?: string
}

/** The desktop's promise of its nonce, sent before it has seen the phone's (protocol §6.1). */
interface PairingCommitment {
  /** SHA-256, 64 lowercase hex characters. */
  commitment: string
}
/** `pairing_nonce` and `pairing_reveal`: 32 random bytes of one side. */
interface PairingNonce {
  /** 64 lowercase hex characters. */
  nonce: string
}
type PairingConfirm = Record<string, never>

interface DesktopInfo {
  name: string
  appVersion: string
}

/** Survey this phone was paired to, sent in `auth_ok` (protocol §8.5). */
export interface SurveyResume {
  surveyId: string
  /** 1-based position the desktop will ask for next. */
  pointIndex: number
  pointCount: number
  /** Point ids already stored on the desktop; never recorded again. */
  capturedPointIds?: string[]
  /** Whether the desktop has the survey loaded, so `survey_join` works now. */
  active?: boolean
}

export interface AuthOk {
  sessionToken: string
  pairingToken?: string
  expiresInSec: number
  desktop: DesktopInfo
  capabilities: Capability[]
  resume?: SurveyResume
}

export interface Ack {
  replyTo: string
  requestType: string
  ok: true
}

interface ErrorPayload {
  code: ErrorCode
  message: string
  retryable: boolean
  replyTo?: string
  details?: Record<string, unknown>
}

export interface ProfileSummary {
  id: string
  name: string
  kind: ProfileKind
  correctionEnabled: boolean
}

interface OutputInfo {
  deviceId: string
  name: string
  sampleRateHz: number
  channels: number
}

interface SurveyStatus {
  surveyId: string
  pointIndex: number
  pointCount: number
  role: SurveyRole
}

export interface State {
  seq: number
  volume: number
  mute: boolean
  /** The main switch, named Neutrafi. */
  neutrafiEnabled: boolean
  bypassed: boolean
  /** Whether audio runs through the desktop now (v1.7); absent on older desktops. */
  processing?: boolean
  /** What is in the sound now, as the desktop's status names it after its dot. Empty only offline. */
  plays: string
  activeProfileId?: string
  profiles: ProfileSummary[]
  output?: OutputInfo
  outputs?: OutputInfo[]
  headroomDb: number
  survey?: SurveyStatus
  updatedAt?: string
  effectState?: string
  effectMessage?: string
}

interface SetVolume {
  volume: number
}
interface SetMute {
  mute: boolean
}
interface SetNeutrafi {
  enabled: boolean
}
type BypassHold = Record<string, never>
type BypassRelease = Record<string, never>
type ForgetDevice = Record<string, never>
interface SwitchProfile {
  profileId: string
}
interface SwitchOutput {
  deviceId: string
}
/** Redacted phone event log for the desktop log folder (v1.6). */
interface PhoneLog {
  text: string
}

interface SurveyJoin {
  surveyId?: string
  role: SurveyRole
}
type SurveyLeave = Record<string, never>

export interface MapPoint {
  id: string
  label: string
  xM: number
  yM: number
  status: PointStatus
  uncertaintyRadiusM?: number
}

interface MapSpeaker {
  id: string
  label: string
  xM: number
  yM: number
}

interface MapSeat {
  xM: number
  yM: number
}

export interface SurveyMap {
  widthM: number
  heightM: number
  speakers: MapSpeaker[]
  seat: MapSeat
  points: MapPoint[]
}

interface Uncertainty {
  radiusM: number
  improvedPct?: number
}

interface Guidance {
  action: GuidanceAction
  directionDeg?: number
  distanceM?: number
  text: string
}

interface LevelReading {
  dbfs: number
  snrDb: number
  clipping: boolean
}

export interface PositionGuidance {
  surveyId: string
  pointIndex: number
  pointCount: number
  nextPoint: MapPoint
  map: SurveyMap
  uncertainty: Uncertainty
  guidance: Guidance
  level?: LevelReading
}

export interface CaptureRequest {
  surveyId: string
  pointId: string
  durationMs: number
  sampleRateHz: 48000
  channels: 1
  encoding: 'f32le'
  maxChunkBytes: number
  outputRoute?: number[]
}

interface CaptureReady {
  surveyId: string
  pointId: string
  capturedAtMs?: number
}

export interface CaptureUpload {
  surveyId: string
  pointId: string
  sequence: number
  sampleCount: number
  pcmBase64: string
  sha256: string
  final: boolean
  capturedAtMs?: number
}

interface CaptureMetrics {
  snrDb: number
  driftMs: number
  driftPpm?: number
  positionUncertaintyM: number
}

interface UncertaintyDelta {
  beforeRadiusM: number
  afterRadiusM: number
  improvedPct: number
}

export interface ResponsePoint {
  frequencyHz: number
  splDb: number
}

export interface CaptureResult {
  surveyId: string
  pointId: string
  accepted: boolean
  reason?: string
  warning?: string
  metrics: CaptureMetrics
  uncertainty: UncertaintyDelta
  responsePreview?: ResponsePoint[]
}

interface SurveyEnded {
  surveyId: string
  reason: SurveyEndReason
}

/** v1.3 phone remote: the calibration step the desktop shows. */
export type RemoteViewId =
  | 'setup_confirm'
  | 'speakers'
  | 'levels'
  | 'area'
  | 'measure'
  | 'results'
  | 'target'
  | 'strength'
  | 'listen'
  | 'apply'
  | 'done'
  | 'error'

/** v1.3 phone remote: an action the phone may send. */
export type RemoteActionId =
  | 'confirm_setup'
  | 'choose_area'
  | 'start_capture'
  | 'retry'
  | 'skip'
  | 'stop_here'
  | 'continue'
  | 'remove_spot'
  | 'pick_target'
  | 'fine_tune'
  | 'set_addon'
  | 'set_strength'
  | 'ab_select'
  | 'blind_answer'
  | 'keep_previous'
  | 'apply'

/*
 * `remote_view.data` per view. The schema only says "object"; these shapes are
 * what the phone reads. Fields are optional where the phone shows a fallback.
 * `protocol/remoteViewData.ts` narrows each field when the message arrives.
 */
export interface RemoteViewCopy {
  title?: string
  body?: string
}

export interface SetupRow {
  label?: string
  value?: string
  warn?: boolean
}

export interface SetupConfirmData extends RemoteViewCopy {
  rows?: SetupRow[]
}

export interface SpeakerEntry {
  side?: string
  state?: string
}

export interface SpeakersData extends RemoteViewCopy {
  speakers?: SpeakerEntry[]
  spacingM?: number
}

export type MeterTone = 'good' | 'warn' | 'bad'

export interface LevelsData extends RemoteViewCopy {
  prompt?: string
  meter?: { levelDb?: number; tone?: MeterTone }
}

export interface AreaChoice {
  area?: string
  label?: string
  description?: string
}

export interface AreaData extends RemoteViewCopy {
  selected?: string
  choices?: AreaChoice[]
}

export type RingState = 'todo' | 'next' | 'done'

export interface MapRingData {
  xM?: number
  yM?: number
  radiusM?: number
  state?: RingState
}

export interface MeasureData extends RemoteViewCopy {
  status?: string
  spots?: { captured?: number; min?: number; max?: number }
  settled?: boolean
  rings?: MapRingData[]
}

export interface SpotRow {
  pointId?: string
  label?: string
  excluded?: boolean
}

export interface ResultsData extends RemoteViewCopy {
  lines?: string[]
  spots?: SpotRow[]
}

export interface RoomCard {
  id?: string
  name?: string
  description?: string
  selected?: boolean
}

export interface SavedTarget {
  id?: string
  name?: string
  selected?: boolean
}

export interface TargetData extends RemoteViewCopy {
  cards?: RoomCard[]
  saved?: SavedTarget[]
  fineTune?: { bassDb?: number; trebleDb?: number }
  addons?: { night?: boolean; dialogue?: boolean }
}

export interface StrengthChoice {
  strength?: string
  label?: string
  description?: string
}

export interface StrengthData extends RemoteViewCopy {
  selected?: string
  rangeNote?: string
  choices?: StrengthChoice[]
}

export interface ListenData extends RemoteViewCopy {
  side?: string
  labels?: { a?: string; b?: string }
  blind?: { trialId?: string; trial?: number; trials?: number }
}

export interface ApplyData extends RemoteViewCopy {
  status?: string
}

/** Each view id mapped to its `data` shape; `done` and `error` carry copy only. */
export interface RemoteViewDataMap {
  setup_confirm: SetupConfirmData
  speakers: SpeakersData
  levels: LevelsData
  area: AreaData
  measure: MeasureData
  results: ResultsData
  target: TargetData
  strength: StrengthData
  listen: ListenData
  apply: ApplyData
  done: RemoteViewCopy
  error: RemoteViewCopy
}

interface RemoteViewEnvelope {
  surveyId: string
  /** Increases with every view change; actions carry it back. */
  revision: number
  /** Actions the desktop accepts now; the phone shows only these. */
  actions: RemoteActionId[]
}

/** A `remote_view`, discriminated by its `view` id. */
export type RemoteView = RemoteViewEnvelope &
  {
    [V in RemoteViewId]: { view: V; data: RemoteViewDataMap[V] }
  }[RemoteViewId]

export interface RemoteAction {
  surveyId: string
  revision: number
  action: RemoteActionId
  value?: Record<string, unknown>
}

type StreamPurpose = 'locate' | 'level'

interface MicStreamRequest {
  surveyId: string
  /** 1–65535, tags the binary OVS1 frames. */
  streamNo: number
  purpose: StreamPurpose
  sampleRateHz: 48000
  encoding: SampleEncoding
  /** 480–4800 samples per binary frame. */
  frameSamples: number
  /** 1–900; the phone stops by itself after this. */
  maxSeconds: number
}

export interface MicStreamStop {
  surveyId: string
  streamNo: number
  reason?: string
}

type Tracking = 'ok' | 'searching' | 'lost'
type LocateBand = 'a' | 'b' | 'c'

export interface PositionUpdate {
  surveyId: string
  xM: number
  yM: number
  /** 1-sigma radius in metres. */
  uncertaintyM: number
  tracking: Tracking
  still: boolean
  band?: LocateBand
}

interface MotionState {
  surveyId: string
  still: boolean
}

interface Envelope<T extends string, P> {
  protocol: typeof PROTOCOL_NAME
  version: ProtocolVersion
  id: string
  type: T
  payload: P
}

type HelloMessage = Envelope<'hello', Hello>
type HelloAckMessage = Envelope<'hello_ack', HelloAck>
type AuthMessage = Envelope<'auth', Auth>
type PairingCommitmentMessage = Envelope<'pairing_commitment', PairingCommitment>
type PairingNonceMessage = Envelope<'pairing_nonce', PairingNonce>
type PairingRevealMessage = Envelope<'pairing_reveal', PairingNonce>
type PairingConfirmMessage = Envelope<'pairing_confirm', PairingConfirm>
type AuthOkMessage = Envelope<'auth_ok', AuthOk>
export type AckMessage = Envelope<'ack', Ack>
export type ErrorMessage = Envelope<'error', ErrorPayload>
type StateMessage = Envelope<'state', State>
type SetVolumeMessage = Envelope<'set_volume', SetVolume>
type SetMuteMessage = Envelope<'set_mute', SetMute>
type SetNeutrafiMessage = Envelope<'set_neutrafi', SetNeutrafi>
type BypassHoldMessage = Envelope<'bypass_hold', BypassHold>
type BypassReleaseMessage = Envelope<'bypass_release', BypassRelease>
type ForgetDeviceMessage = Envelope<'forget_device', ForgetDevice>
type SwitchProfileMessage = Envelope<'switch_profile', SwitchProfile>
type SwitchOutputMessage = Envelope<'switch_output', SwitchOutput>
type PhoneLogMessage = Envelope<'phone_log', PhoneLog>
type SurveyJoinMessage = Envelope<'survey_join', SurveyJoin>
type SurveyLeaveMessage = Envelope<'survey_leave', SurveyLeave>
type PositionGuidanceMessage = Envelope<'position_guidance', PositionGuidance>
type CaptureRequestMessage = Envelope<'capture_request', CaptureRequest>
export type CaptureReadyMessage = Envelope<'capture_ready', CaptureReady>
type CaptureUploadMessage = Envelope<'capture_upload', CaptureUpload>
type CaptureResultMessage = Envelope<'capture_result', CaptureResult>
type SurveyEndedMessage = Envelope<'survey_ended', SurveyEnded>
type RemoteViewMessage = Envelope<'remote_view', RemoteView>
type RemoteActionMessage = Envelope<'remote_action', RemoteAction>
export type MicStreamRequestMessage = Envelope<'mic_stream_request', MicStreamRequest>
type MicStreamStopMessage = Envelope<'mic_stream_stop', MicStreamStop>
type PositionUpdateMessage = Envelope<'position_update', PositionUpdate>
type MotionStateMessage = Envelope<'motion_state', MotionState>

export type Message =
  | HelloMessage
  | HelloAckMessage
  | AuthMessage
  | PairingCommitmentMessage
  | PairingNonceMessage
  | PairingRevealMessage
  | PairingConfirmMessage
  | AuthOkMessage
  | AckMessage
  | ErrorMessage
  | StateMessage
  | SetVolumeMessage
  | SetMuteMessage
  | SetNeutrafiMessage
  | BypassHoldMessage
  | BypassReleaseMessage
  | ForgetDeviceMessage
  | SwitchProfileMessage
  | SwitchOutputMessage
  | PhoneLogMessage
  | SurveyJoinMessage
  | SurveyLeaveMessage
  | PositionGuidanceMessage
  | CaptureRequestMessage
  | CaptureReadyMessage
  | CaptureUploadMessage
  | CaptureResultMessage
  | SurveyEndedMessage
  | RemoteViewMessage
  | RemoteActionMessage
  | MicStreamRequestMessage
  | MicStreamStopMessage
  | PositionUpdateMessage
  | MotionStateMessage

export type MessageType = Message['type']

export type ClientMessage = Extract<
  Message,
  {
    type:
      | 'hello'
      | 'auth'
      | 'pairing_nonce'
      | 'pairing_confirm'
      | 'set_volume'
      | 'set_mute'
      | 'set_neutrafi'
      | 'bypass_hold'
      | 'bypass_release'
      | 'forget_device'
      | 'switch_profile'
      | 'switch_output'
      | 'phone_log'
      | 'survey_join'
      | 'survey_leave'
      | 'capture_ready'
      | 'capture_upload'
      | 'remote_action'
      | 'mic_stream_stop'
      | 'motion_state'
  }
>

export type ServerEvent = Extract<
  Message,
  {
    type:
      | 'hello_ack'
      | 'pairing_commitment'
      | 'pairing_reveal'
      | 'auth_ok'
      | 'ack'
      | 'error'
      | 'state'
      | 'position_guidance'
      | 'capture_request'
      | 'capture_result'
      | 'survey_ended'
      | 'remote_view'
      | 'mic_stream_request'
      | 'mic_stream_stop'
      | 'position_update'
  }
>
