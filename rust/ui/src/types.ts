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

interface ParametricEq {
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
  /** The output this EQ belongs to: a device or group id, empty before the first one. */
  output: string
  settings: GlobalEq
  /** Library entry the EQ was loaded from or last saved to. */
  entryId: string | null
  /** The preamp that keeps all this output plays, target and correction too, at full scale. */
  suggestedPreampDb: number
  sampleRate: number
  /** What the EQ does, preamp included. The left side when the sides differ. */
  response: ResponsePoint[]
  /** The right side, when a filter for one side makes it differ from the left. */
  responseRight: ResponsePoint[] | null
  stageCount: number
  bandCount: number
  graphicBandCount: number
}

export interface AudioStatus {
  running: boolean
  sampleRate: number
  bufferFrames: number
  latencySamples?: number
  latencyMs?: number
  message: string
  /** An audio callback hit an internal error; the original sound plays. */
  correctionFaulted?: boolean
  /** Bit-perfect when Neutrafi is off: Neutrafi is out of the audio path (macOS). */
  steppedAside?: boolean
  /** Windows: what the effect is doing. */
  effectState?: string
  /** Windows: output the Set up button acts on when Neutrafi is not set up. */
  setupOutputId?: string
  setupOutputName?: string
  /** The engine starts now; `message` says whether macOS waits for an answer. */
  starting?: boolean
  /** Nothing runs because the sound of a measurement plays; it starts again after. */
  measuring?: boolean
  /** Why the last start failed, while the main switch is on and nothing runs. */
  startError?: string | null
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

interface ProfileEq {
  target: TargetRef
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

/** Room target card ids, matching `nf_target::room::RoomTargetPreset`. */
export type RoomTargetPreset =
  | 'livingRoomWarm'
  | 'naturalSlope'
  | 'roomAdaptive'
  | 'classicHifi'
  | 'studioFlat'
  | 'studioReference'
  | 'cinemaLarge'
  | 'cinemaSmall'
  | 'movieImpact'
  | 'relaxed'
  | 'tightBass'

/** A custom room target curve, matching `nf_target::curve_file::CustomCurve`. */
export interface CustomCurve {
  /** Points at strictly increasing frequencies. */
  points: { hz: number; db: number }[]
}

/** A room target, matching `nf_target::room::RoomTarget`. */
export interface RoomTarget {
  preset: RoomTargetPreset
  adaptiveSlopeDbPerOct: number
  fineTune: { bassDb: number; trebleDb: number }
  nightAmount: number
  dialogue: boolean
  /** Replaces the card's curve; `preset` stays as the card it was based on. */
  custom?: CustomCurve
}

type Correction =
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
      /** Room target the bands were designed toward; absent for a finished correction. */
      target?: RoomTarget
      /** Targets saved by name for this room. */
      savedTargets?: { name: string; target: RoomTarget }[]
    }

type CorrectionSource = 'none' | 'room' | 'headphone'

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
  /** False while Neutrafi is off or bypassed, so the target and the EQ are not in the sound. */
  eqHeard: boolean
  /** The EQ has a filter or a preamp to apply; a flat one changes nothing. */
  eqActive: boolean
  /** The output's target has a filter to apply. Never with a room correction. */
  targetActive: boolean
  /** Listen-step loudness offset in dB matching the two Compare branches; 0 when closed. */
  compareOffsetDb: number
  /** Automatic attenuation (<= 0 dB) of the sound heard now; 0 while Neutrafi is off. */
  headroomDb: number
  preampDb: number
  peakGainDb: number
  peakFrequencyHz: number
  stageCount: number
  sampleRate: number
  /** Applied "Align arrival times" delay, (left, right) in milliseconds. */
  channelDelayMs: [number, number]
  /** The output all of this belongs to, by device or group id. */
  output: string | null
  /** What is in the sound now, as the status names it after its dot. Rust picks the words. */
  plays: string
  /** Why the correction of that output is left out of the sound, if it is. */
  correctionError: string | null
}

/** What one output plays (correction_commands/sounds.rs). */
export interface OutputSound {
  /** What the output was called when it was last connected. */
  name: string
  /** The profile that holds its correction, or null. */
  correction: string | null
  target: TargetRef
  eq: GlobalEq
  /** Library entry the EQ was loaded from or last saved to. */
  eqEntry: string | null
}

export interface OutputSounds {
  /** Device or group id of the output that plays. */
  playing: string | null
  /** By device or group id. An output without an entry was never changed. */
  sounds: Record<string, OutputSound>
}

/** Channel routing of the temporary Check stage (check_commands.rs). */
type CheckMix = 'stereo' | 'mono' | 'left' | 'right'

type CheckDevice =
  | { kind: 'builtIn'; id: string }
  /** Equalizer APO filter text, kept only in memory. */
  | { kind: 'file'; name: string; text: string }

export interface CheckSettings {
  mix: CheckMix
  /** Level offset in dB, -40..+6. */
  offsetDb: number
  device: CheckDevice | null
}

export interface CheckSnapshot {
  settings: CheckSettings
  /** True when the override changes what is heard. */
  active: boolean
  /** True while system audio runs through the Check stage. */
  live: boolean
  /** Automatic level match applied to the emulation, in dB. */
  matchDb: number
}

interface OutputBinding {
  platform: string
  deviceUid: string
  sampleRate: number
  channelMap: string[]
}

interface Safety {
  headroomDb: number
  autoGain: boolean
  limiterCeilingDbfs: number
}

type LatencyMode = 'zeroLatency' | 'balanced' | 'linearPhase'

interface ProvenanceEntry {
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
  eq: ProfileEq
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

/** A phone that sent the right code and waits to be allowed. */
export interface RemotePairingQuestion {
  id: number
  /** The name the phone gave itself. */
  phoneName: string
  /** Six digits the phone must show as well. */
  number: string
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
  pairingQuestion?: RemotePairingQuestion | null
  /** Authenticated phone connections open right now (sockets, not devices). */
  connectedPhones: number
  /** Paired device ids with at least one open authenticated connection. */
  connectedDeviceIds: string[]
  /** Why the listener could not start, when it failed. */
  error?: string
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

type RemoteCapturePhase = 'pending' | 'ready' | 'playing' | 'uploading' | 'captured' | 'failed'

type RemoteSurveyPointStatus = 'pending' | 'current' | 'captured'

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
interface RemoteSurveyRestoreFailure {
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
  /** A phone has joined the survey and can record. */
  phoneConnected: boolean
  survey?: RemoteSurveySnapshot
  pairing?: RemotePairing
  remote: RemoteStatus
}

/** EQ file formats the EQ tab imports (detected from the text). */
export type EqFileFormat = 'apo' | 'rew' | 'autoEq' | 'graphicEq' | 'csv'

/** Formats the EQ tab's Export menu writes. */
export type EqExportFormat = 'apo' | 'autoEq' | 'graphicEq' | 'csv'

type EqLibraryKind = 'my' | 'imported'

/** A saved ("My EQ") or imported EQ in the EQ tab's library rail. */
export interface EqLibraryEntry {
  id: string
  name: string
  kind: EqLibraryKind
  sourceFormat?: EqFileFormat
  fileName?: string
  sha256?: string
  createdAtMs: number
  updatedAtMs: number
  eq: GlobalEq
}

/** A library entry to save; without `id` a new entry is created. */
export interface EqLibraryDraft {
  id?: string
  name: string
  kind: EqLibraryKind
  sourceFormat?: EqFileFormat
  fileName?: string
  sha256?: string
  eq: GlobalEq
}

interface EqSkippedLine {
  line: number
  command: string
  reason: string
}

/** What an EQ file becomes, previewed before anything changes. */
export interface EqImport {
  format: EqFileFormat
  formatLabel: string
  sha256: string
  /** Every filter in the file, even past the band budget (see `overBudget`). */
  eq: GlobalEq
  filterCount: number
  pointCount: number
  maxFilters: number
  overBudget: boolean
  skipped: EqSkippedLine[]
  correction: HeadphoneCorrection | null
  correctionError: string | null
}
