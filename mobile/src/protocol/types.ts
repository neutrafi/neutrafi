/**
 * Neutrafi Remote Protocol v1 — typed messages.
 *
 * These types mirror `docs/protocol/schema.json` exactly. The companion is a
 * separate MIT/Apache-2.0 client; see `NOTICE`. No GPL desktop code is linked
 * or copied here.
 */

export const PROTOCOL_NAME = 'neutrafi.remote' as const;
export const PROTOCOL_VERSION = 1 as const;
export const CAPTURE_SAMPLE_RATE_HZ = 48_000;
export const CAPTURE_CHANNELS = 1;

export type ProtocolVersion = typeof PROTOCOL_VERSION;
export type Platform = 'ios' | 'android' | 'other';
export type Capability = 'control' | 'survey_mic';
export type AuthMethod = 'pairing_token' | 'pairing_code' | 'session_token';
export type ProfileKind = 'speaker' | 'headphone' | 'none';
export type PointStatus = 'pending' | 'current' | 'captured';
export type GuidanceAction = 'move' | 'hold' | 'wait' | 'done';
export type SurveyEndReason = 'completed' | 'cancelled' | 'desktop_ended';
export type SurveyRole = 'phone_mic';
export type SampleEncoding = 'f32le';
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
  | 'internal';

export interface Hello {
  clientName: string;
  clientVersion: string;
  platform: Platform;
  capabilities: Capability[];
}

export interface HelloAck {
  serverName: string;
  desktopName: string;
  protocolVersion: ProtocolVersion;
  authMethods: AuthMethod[];
  capabilities: Capability[];
}

export interface Auth {
  method: AuthMethod;
  token?: string;
  code?: string;
  deviceName?: string;
}

export interface DesktopInfo {
  name: string;
  appVersion: string;
}

/** Survey this phone was paired to, sent in `auth_ok` (protocol §8.5). */
export interface SurveyResume {
  surveyId: string;
  /** 1-based position the desktop will ask for next. */
  pointIndex: number;
  pointCount: number;
  /** Point ids already stored on the desktop; never recorded again. */
  capturedPointIds?: string[];
  /** Whether the desktop has the survey loaded, so `survey_join` works now. */
  active?: boolean;
}

export interface AuthOk {
  sessionToken: string;
  pairingToken?: string;
  expiresInSec: number;
  desktop: DesktopInfo;
  capabilities: Capability[];
  resume?: SurveyResume;
}

export interface Ack {
  replyTo: string;
  requestType: string;
  ok: true;
}

export interface ErrorPayload {
  code: ErrorCode;
  message: string;
  retryable: boolean;
  replyTo?: string;
  details?: Record<string, unknown>;
}

export interface ProfileSummary {
  id: string;
  name: string;
  kind: ProfileKind;
  correctionEnabled: boolean;
}

export interface OutputInfo {
  deviceId: string;
  name: string;
  sampleRateHz: number;
  channels: number;
}

export interface SurveyStatus {
  surveyId: string;
  pointIndex: number;
  pointCount: number;
  role: SurveyRole;
}

export interface State {
  seq: number;
  volume: number;
  mute: boolean;
  correctionEnabled: boolean;
  bypassed: boolean;
  activeProfileId?: string;
  profiles: ProfileSummary[];
  output?: OutputInfo;
  headroomDb: number;
  survey?: SurveyStatus;
  updatedAt?: string;
}

export interface SetVolume {
  volume: number;
}
export interface SetMute {
  mute: boolean;
}
export interface SetCorrection {
  enabled: boolean;
}
export type BypassHold = Record<string, never>;
export type BypassRelease = Record<string, never>;
export interface SwitchProfile {
  profileId: string;
}

export interface SurveyJoin {
  surveyId?: string;
  role: SurveyRole;
}

export interface MapPoint {
  id: string;
  label: string;
  xM: number;
  yM: number;
  status: PointStatus;
  uncertaintyRadiusM?: number;
}

export interface MapSpeaker {
  id: string;
  label: string;
  xM: number;
  yM: number;
}

export interface MapSeat {
  xM: number;
  yM: number;
}

export interface SurveyMap {
  widthM: number;
  heightM: number;
  speakers: MapSpeaker[];
  seat: MapSeat;
  points: MapPoint[];
}

export interface Uncertainty {
  radiusM: number;
  improvedPct?: number;
}

export interface Guidance {
  action: GuidanceAction;
  directionDeg?: number;
  distanceM?: number;
  text: string;
}

export interface LevelReading {
  dbfs: number;
  snrDb: number;
  clipping: boolean;
}

export interface PositionGuidance {
  surveyId: string;
  pointIndex: number;
  pointCount: number;
  nextPoint: MapPoint;
  map: SurveyMap;
  uncertainty: Uncertainty;
  guidance: Guidance;
  level?: LevelReading;
}

export interface CaptureRequest {
  surveyId: string;
  pointId: string;
  durationMs: number;
  sampleRateHz: 48000;
  channels: 1;
  encoding: 'f32le';
  maxChunkBytes: number;
  outputRoute?: number[];
}

export interface CaptureReady {
  surveyId: string;
  pointId: string;
  capturedAtMs?: number;
}

export interface CaptureUpload {
  surveyId: string;
  pointId: string;
  sequence: number;
  sampleCount: number;
  pcmBase64: string;
  sha256: string;
  final: boolean;
  capturedAtMs?: number;
}

export interface CaptureMetrics {
  snrDb: number;
  driftMs: number;
  driftPpm?: number;
  positionUncertaintyM: number;
}

export interface UncertaintyDelta {
  beforeRadiusM: number;
  afterRadiusM: number;
  improvedPct: number;
}

export interface ResponsePoint {
  frequencyHz: number;
  splDb: number;
}

export interface CaptureResult {
  surveyId: string;
  pointId: string;
  accepted: boolean;
  reason?: string;
  warning?: string;
  metrics: CaptureMetrics;
  uncertainty: UncertaintyDelta;
  responsePreview?: ResponsePoint[];
}

export interface SurveyEnded {
  surveyId: string;
  reason: SurveyEndReason;
}

export interface Envelope<T extends string, P> {
  protocol: typeof PROTOCOL_NAME;
  version: ProtocolVersion;
  id: string;
  type: T;
  payload: P;
}

export type HelloMessage = Envelope<'hello', Hello>;
export type HelloAckMessage = Envelope<'hello_ack', HelloAck>;
export type AuthMessage = Envelope<'auth', Auth>;
export type AuthOkMessage = Envelope<'auth_ok', AuthOk>;
export type AckMessage = Envelope<'ack', Ack>;
export type ErrorMessage = Envelope<'error', ErrorPayload>;
export type StateMessage = Envelope<'state', State>;
export type SetVolumeMessage = Envelope<'set_volume', SetVolume>;
export type SetMuteMessage = Envelope<'set_mute', SetMute>;
export type SetCorrectionMessage = Envelope<'set_correction', SetCorrection>;
export type BypassHoldMessage = Envelope<'bypass_hold', BypassHold>;
export type BypassReleaseMessage = Envelope<'bypass_release', BypassRelease>;
export type SwitchProfileMessage = Envelope<'switch_profile', SwitchProfile>;
export type SurveyJoinMessage = Envelope<'survey_join', SurveyJoin>;
export type PositionGuidanceMessage = Envelope<'position_guidance', PositionGuidance>;
export type CaptureRequestMessage = Envelope<'capture_request', CaptureRequest>;
export type CaptureReadyMessage = Envelope<'capture_ready', CaptureReady>;
export type CaptureUploadMessage = Envelope<'capture_upload', CaptureUpload>;
export type CaptureResultMessage = Envelope<'capture_result', CaptureResult>;
export type SurveyEndedMessage = Envelope<'survey_ended', SurveyEnded>;

export type Message =
  | HelloMessage
  | HelloAckMessage
  | AuthMessage
  | AuthOkMessage
  | AckMessage
  | ErrorMessage
  | StateMessage
  | SetVolumeMessage
  | SetMuteMessage
  | SetCorrectionMessage
  | BypassHoldMessage
  | BypassReleaseMessage
  | SwitchProfileMessage
  | SurveyJoinMessage
  | PositionGuidanceMessage
  | CaptureRequestMessage
  | CaptureReadyMessage
  | CaptureUploadMessage
  | CaptureResultMessage
  | SurveyEndedMessage;

export type MessageType = Message['type'];

export type ClientMessage = Extract<
  Message,
  {
    type:
      | 'hello'
      | 'auth'
      | 'set_volume'
      | 'set_mute'
      | 'set_correction'
      | 'bypass_hold'
      | 'bypass_release'
      | 'switch_profile'
      | 'survey_join'
      | 'capture_ready'
      | 'capture_upload';
  }
>;

export type ServerEvent = Extract<
  Message,
  {
    type:
      | 'hello_ack'
      | 'auth_ok'
      | 'ack'
      | 'error'
      | 'state'
      | 'position_guidance'
      | 'capture_request'
      | 'capture_result'
      | 'survey_ended';
  }
>;
