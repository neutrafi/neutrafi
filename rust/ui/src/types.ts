export const GRAPHIC_FREQUENCIES = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000] as const

export type FilterKind =
  'peaking' | 'lowShelf' | 'highShelf' | 'lowPass' | 'highPass' | 'notch' | 'bandPass' | 'allPass'

export type Channel = 'both' | 'left' | 'right'

export interface ParametricBand {
  enabled: boolean
  kind: FilterKind
  frequencyHz: number
  gainDb: number
  q: number
  channel: Channel
}

export interface GraphicEq {
  enabled: boolean
  bandsDb: number[]
}

export interface ParametricEq {
  enabled: boolean
  bands: ParametricBand[]
}

export interface GlobalEq {
  enabled: boolean
  preampDb: number
  graphic: GraphicEq
  parametric: ParametricEq
}

export interface ResponsePoint {
  hz: number
  db: number
}

export interface UiState {
  settings: GlobalEq
  suggestedPreampDb: number
  sampleRate: number
  response: ResponsePoint[]
  stageCount: number
  bandCount: number
  graphicBandCount: number
}

export interface AudioStatus {
  running: boolean
  sampleRate: number
  bufferFrames: number
  message: string
}

export type ProfileKind = 'room' | 'headphone' | 'flat'

export interface ProfileSummary {
  id: string
  name: string
  kind: ProfileKind
  meta: string
}

export interface ProfileList {
  profiles: ProfileSummary[]
  activeId: string | null
}

export type ProfileTargetPreset = 'preference' | 'flat' | 'gentleTilt' | 'bassForward'

export interface TargetParams {
  bassDb: number
  tiltDbAt20k: number
  trebleDb: number
}

export interface TargetShape {
  earGainDb: number
}

export interface TargetRef {
  preset: ProfileTargetPreset
  params?: TargetParams
  shape?: TargetShape
}

export interface Tone {
  target: TargetRef
  userEq: GlobalEq
}

export type HeadphoneCorrectionKind = 'parametric' | 'graphic' | 'response'

export interface HeadphoneCorrection {
  modelName: string
  source: string
  fileSha256: string
  kind: HeadphoneCorrectionKind
  bands: ParametricBand[]
  points: ResponsePoint[]
  preampDb: number
}

export type Correction =
  | { mode: 'none' }
  | ({ mode: 'headphone' } & HeadphoneCorrection)
  | {
      mode: 'room'
      profileId: string
      path: string
      sha256: string
      /** Executable bands for the dedicated Correction stage. */
      bands?: ParametricBand[]
      preampDb?: number
      channelDelayMs?: { left: number; right: number }
    }

export type CorrectionSource = 'none' | 'room' | 'headphone'

/** Editable document for the dedicated Correction stage. */
export interface CorrectionSettings {
  enabled: boolean
  source: CorrectionSource
  bands: ParametricBand[]
  preampDb: number
}

/** UI/diagnostics view of the Correction stage. */
export interface CorrectionSnapshot {
  settings: CorrectionSettings
  bypassed: boolean
  /** Total attenuation (<= 0 dB) of the branch currently heard. */
  headroomDb: number
  /** Total attenuation of the corrected branch; each branch has its own. */
  activeHeadroomDb: number
  /** Total attenuation of the bypassed branch. */
  bypassHeadroomDb: number
  preampDb: number
  peakGainDb: number
  peakFrequencyHz: number
  stageCount: number
  sampleRate: number
  /** Applied "Align arrival times" delay, (left, right) in milliseconds. */
  channelDelayMs: [number, number]
}

export interface OutputBinding {
  platform: string
  deviceUid: string
  sampleRate: number
  channelMap: string[]
}

export interface Safety {
  headroomDb: number
  autoGain: boolean
  limiterCeilingDbfs: number
}

export type LatencyMode = 'zeroLatency' | 'balanced' | 'linearPhase'

export interface ProvenanceEntry {
  source: string
  licence: string
  retrievedAt: string
  sha256: string
}

export interface Profile {
  schemaVersion: 1
  kind: 'neutrafi.profile'
  id: string
  name: string
  output: OutputBinding
  correction: Correction
  tone: Tone
  safety: Safety
  latencyMode: LatencyMode
  provenance: ProvenanceEntry[]
}

export interface ToastMessage {
  text: string
  tone: 'muted' | 'good' | 'error'
}

export const FILTER_TYPES: ReadonlyArray<{
  value: FilterKind
  label: string
  usesGain: boolean
}> = [
  { value: 'peaking', label: 'PK', usesGain: true },
  { value: 'lowShelf', label: 'LS', usesGain: true },
  { value: 'highShelf', label: 'HS', usesGain: true },
  { value: 'lowPass', label: 'LP', usesGain: false },
  { value: 'highPass', label: 'HP', usesGain: false },
  { value: 'notch', label: 'NO', usesGain: false },
  { value: 'bandPass', label: 'BP', usesGain: false },
  { value: 'allPass', label: 'AP', usesGain: false },
]

export const CHANNELS: ReadonlyArray<{ value: Channel; label: string }> = [
  { value: 'both', label: 'B' },
  { value: 'left', label: 'L' },
  { value: 'right', label: 'R' },
]

/** Desktop Remote settings (protocol v1). */
export interface RemotePairing {
  code: string
  uri: string
  expiresAtMs: number
  expiresInSec: number
}

export interface RemoteStatus {
  enabled: boolean
  running: boolean
  desktopName: string
  pin?: string
  port?: number
  host?: string
  path?: string
  mdns: boolean
  pairing?: RemotePairing
  /** Authenticated phone connections open right now (sockets, not devices). */
  connectedPhones: number
  /** Paired device ids with at least one open authenticated connection. */
  connectedDeviceIds: string[]
}

export interface RemoteDevice {
  id: string
  label: string
  pairedAt: string
  lastSeenAt?: string
  /** True while the phone holds an authenticated connection. */
  connected: boolean
}

export interface RemoteDevices {
  devices: RemoteDevice[]
}

/** One phone capture after deconvolution into a room IR. */
export interface RemoteSurveyCapture {
  pointId: string
  sampleCount: number
  sha256: string
  snrDb?: number
  directDelaySamples?: number
  onsetDelaySamples?: number
  driftPpm?: number
  driftMs?: number
  warning?: string
  playbackStartHostTimeNs?: number
  irPath?: string
  irSha256?: string
  analysisId?: string
  capturedAtMs: number
}

export type RemoteCapturePhase =
  | 'pending'
  | 'ready'
  | 'playing'
  | 'uploading'
  | 'captured'
  | 'failed'

export type RemoteSurveyPointStatus = 'pending' | 'current' | 'captured'

export interface RemoteSurveyPoint {
  id: string
  label: string
  xM: number
  yM: number
  note: string
  status: RemoteSurveyPointStatus
  captured: boolean
  phase?: RemoteCapturePhase
  playbackStartHostTimeNs?: number
  capture?: RemoteSurveyCapture
}

export interface RemoteSurveySweep {
  startHz: number
  endHz: number
  durationS: number
  fadeS: number
  sampleRateHz: number
  tailMs: number
}

export interface RemoteSurveySnapshot {
  surveyId: string
  name: string
  pointIndex: number
  pointCount: number
  phoneJoined: boolean
  completed: boolean
  startedAtMs: number
  sweep: RemoteSurveySweep
  points: RemoteSurveyPoint[]
  captures: RemoteSurveyCapture[]
  /** Restored from a saved phone link after a desktop restart. */
  resumed?: boolean
  /** Why the last phone join was refused, when it was. */
  joinRejection?: string | null
}

/** A recording that could not be reloaded after a restart. */
export interface RemoteSurveyRestoreFailure {
  position: string
  channel: string
  reason: string
}

/** Result of `remote_survey_resume`. */
export interface RemoteSurveyResume {
  status: RemoteSurveyStatus
  restoredPositions: number
  restoreFailures: RemoteSurveyRestoreFailure[]
}

/** Result of the remote-survey Tauri commands. */
export interface RemoteSurveyStatus {
  active: boolean
  survey?: RemoteSurveySnapshot
  pairing?: RemotePairing
  remote: RemoteStatus
}
