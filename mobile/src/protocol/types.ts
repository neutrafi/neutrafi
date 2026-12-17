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
export type Capability = 'control' | 'survey_mic' | 'remote_actions' | 'mic_stream' | 'motion' | 'switch_output';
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
  | 'internal'
  | 'stale_view';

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
  outputs?: OutputInfo[];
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
export type ForgetDevice = Record<string, never>;
export interface SwitchProfile {
  profileId: string;
}
export interface SwitchOutput {
  deviceId: string;
}

export interface SurveyJoin {
  surveyId?: string;
  role: SurveyRole;
}
export type SurveyLeave = Record<string, never>;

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
  | 'error';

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
  | 'apply';

export interface RemoteView {
  surveyId: string;
  /** Increases with every view change; actions carry it back. */
  revision: number;
  view: RemoteViewId;
  /** Actions the desktop accepts now; the phone shows only these. */
  actions: RemoteActionId[];
  /** View-specific; shapes are fixed with the phone remote screens. */
  data: Record<string, unknown>;
}

export interface RemoteAction {
  surveyId: string;
  revision: number;
  action: RemoteActionId;
  value?: Record<string, unknown>;
}

export type StreamPurpose = 'locate' | 'level';

export interface MicStreamRequest {
  surveyId: string;
  /** 1–65535, tags the binary OVS1 frames. */
  streamNo: number;
  purpose: StreamPurpose;
  sampleRateHz: 48000;
  encoding: SampleEncoding;
  /** 480–4800 samples per binary frame. */
  frameSamples: number;
  /** 1–900; the phone stops by itself after this. */
  maxSeconds: number;
}

export interface MicStreamStop {
  surveyId: string;
  streamNo: number;
  reason?: string;
}

export type Tracking = 'ok' | 'searching' | 'lost';
export type LocateBand = 'a' | 'b' | 'c';

export interface PositionUpdate {
  surveyId: string;
  xM: number;
  yM: number;
  /** 1-sigma radius in metres. */
  uncertaintyM: number;
  tracking: Tracking;
  still: boolean;
  band?: LocateBand;
}

export interface MotionState {
  surveyId: string;
  still: boolean;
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
export type ForgetDeviceMessage = Envelope<'forget_device', ForgetDevice>;
export type SwitchProfileMessage = Envelope<'switch_profile', SwitchProfile>;
export type SwitchOutputMessage = Envelope<'switch_output', SwitchOutput>;
export type SurveyJoinMessage = Envelope<'survey_join', SurveyJoin>;
export type SurveyLeaveMessage = Envelope<'survey_leave', SurveyLeave>;
export type PositionGuidanceMessage = Envelope<'position_guidance', PositionGuidance>;
export type CaptureRequestMessage = Envelope<'capture_request', CaptureRequest>;
export type CaptureReadyMessage = Envelope<'capture_ready', CaptureReady>;
export type CaptureUploadMessage = Envelope<'capture_upload', CaptureUpload>;
export type CaptureResultMessage = Envelope<'capture_result', CaptureResult>;
export type SurveyEndedMessage = Envelope<'survey_ended', SurveyEnded>;
export type RemoteViewMessage = Envelope<'remote_view', RemoteView>;
export type RemoteActionMessage = Envelope<'remote_action', RemoteAction>;
export type MicStreamRequestMessage = Envelope<'mic_stream_request', MicStreamRequest>;
export type MicStreamStopMessage = Envelope<'mic_stream_stop', MicStreamStop>;
export type PositionUpdateMessage = Envelope<'position_update', PositionUpdate>;
export type MotionStateMessage = Envelope<'motion_state', MotionState>;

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
  | ForgetDeviceMessage
  | SwitchProfileMessage
  | SwitchOutputMessage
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
  | MotionStateMessage;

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
      | 'forget_device'
      | 'switch_profile'
      | 'switch_output'
      | 'survey_join'
      | 'survey_leave'
      | 'capture_ready'
      | 'capture_upload'
      | 'remote_action'
      | 'mic_stream_stop'
      | 'motion_state';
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
      | 'survey_ended'
      | 'remote_view'
      | 'mic_stream_request'
      | 'mic_stream_stop'
      | 'position_update';
  }
>;
