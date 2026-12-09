import type { ResponsePoint, RoomTarget } from '@/types'
import type { MeasureInputDevice } from '@/lib/measureApi'
import type { TargetPresetId, TargetValues } from '@/lib/target'

export const SURVEY_STEPS = [
  { id: 'setup', label: 'Setup', heading: 'Setup' },
  { id: 'mic', label: 'Mic', heading: 'Microphone' },
  { id: 'level', label: 'Level', heading: 'Level & noise' },
  { id: 'anchors', label: 'Anchors', heading: 'Reference points' },
  { id: 'points', label: 'Points', heading: 'Sample points' },
  { id: 'measure', label: 'Measure', heading: 'Measuring' },
  { id: 'analyze', label: 'Analyze', heading: 'Analysis' },
  { id: 'target', label: 'Target', heading: 'Target' },
  { id: 'design', label: 'Design', heading: 'Design' },
  { id: 'apply', label: 'Apply', heading: 'Apply' },
  { id: 'verify', label: 'Verify', heading: 'Verify' },
] as const

export type SurveyStepId = (typeof SURVEY_STEPS)[number]['id']
export type SurveyStatus = 'idle' | 'active' | 'finished'
export type SurveyBusy = 'level' | 'capture' | 'analysis' | 'design' | 'save' | 'verify' | null
export type SurveyBudgetId = 'express' | 'quick' | 'standard' | 'thorough'
/** Chosen up front (decision 18): Quick = few positions + defaults, Detailed = every step. */
export type SurveyFlow = 'quick' | 'detailed'
/** Where the measurement microphone is: an input on this Mac or the paired phone. */
export type MicSource = 'device' | 'phone'
export type LevelState = 'too-quiet' | 'good' | 'clipping' | 'noisy'
export type PhoneState = 'closed' | 'waiting' | 'paired' | 'failed'
export type VerificationOutcome = 'pass' | 'marginal' | 'fail'
export type SurveyChannel = 'left' | 'right' | 'both'
export type SurveyChannelMode = 'stereo' | 'both'
export type TimingReference = 'loopback' | 'acoustic' | 'none'

export const SURVEY_BUDGETS: ReadonlyArray<{
  id: SurveyBudgetId
  label: string
  points: number
  minutes: number
  note: string
}> = [
  {
    id: 'express',
    label: 'Quick 3',
    points: 3,
    minutes: 3,
    note: 'Quick 3 is the smallest set the analysis accepts: centre plus left and right.',
  },
  {
    id: 'quick',
    label: 'Light 5',
    points: 5,
    minutes: 4,
    note: 'Light lowers confidence below 200 Hz.',
  },
  {
    id: 'standard',
    label: 'Standard 9',
    points: 9,
    minutes: 8,
    note: 'Standard balances coverage and time.',
  },
  {
    id: 'thorough',
    label: 'Thorough 15',
    points: 15,
    minutes: 12,
    note: 'Thorough tightens the field model below 120 Hz.',
  },
]

export const BUDGET_BY_ID: Record<SurveyBudgetId, (typeof SURVEY_BUDGETS)[number]> = {
  express: SURVEY_BUDGETS[0],
  quick: SURVEY_BUDGETS[1],
  standard: SURVEY_BUDGETS[2],
  thorough: SURVEY_BUDGETS[3],
}

/**
 * Quick mode measures the smallest set the wizard (and the analysis gate,
 * `MIN_POINTS`) accepts. nf-room itself averages whatever positions it is
 * given with no hard minimum; three positions (centre seat plus one either
 * side) is enough to keep a single-position null from dominating the average.
 */
export const QUICK_POINTS = 3

export const SURVEY_FLOWS: Record<
  SurveyFlow,
  { label: string; positions: number; minutes: number; summary: string }
> = {
  quick: {
    label: 'Quick',
    positions: QUICK_POINTS,
    minutes: 5,
    summary: 'Three positions, then one review and one Apply. Defaults for everything else.',
  },
  detailed: {
    label: 'Detailed',
    positions: 9,
    minutes: 12,
    summary: 'Nine positions and every step: anchors, target, design limits and verification.',
  },
}

export const MIC_FILES: ReadonlyArray<{
  id: string
  model: string
  serial: string | null
  orientation: 0 | 30 | 90
  range: string
  note: string
  serialSpecific: boolean
}> = [
  {
    id: 'native',
    model: 'No calibration file',
    serial: null,
    orientation: 0,
    range: 'Relative only',
    note: 'Flat mic assumed',
    serialSpecific: false,
  },
]

export const ANCHOR_SPEAKERS: ReadonlyArray<{ id: string; label: string }> = [
  { id: 'left', label: 'Left' },
  { id: 'right', label: 'Right' },
  { id: 'centre', label: 'Centre' },
  { id: 'sub', label: 'Sub' },
]

export interface SurveySetup {
  input: string
  output: string
  /** Core Audio UID of the selected input; drives the live measurement. */
  inputUid: string
  /** Core Audio UID of the playback device carrying the sweep. */
  outputUid: string
  sampleRate: number
  /** Input channel count of the selected device (drives loopback choice). */
  inputChannels?: number
  outputChannels?: number
  outputPair?: number
  /** `stereo` measures left then right; `both` measures the summed response. */
  channelMode: SurveyChannelMode
  timing: TimingReference
  timingTested: boolean
  timingMessage: string
  /** `phone` skips the Mac microphone and level steps; defaults to `device`. */
  micSource?: MicSource
}

export type PermissionState = 'unknown' | 'notDetermined' | 'restricted' | 'denied' | 'authorized'

export interface ImportedMicInfo {
  fileName: string
  model: string
  serial: string | null
  orientation: 0 | 30 | 90 | null
  pointCount: number
  minHz: number
  maxHz: number
}

export interface SurveyWarning {
  code: string
  message: string
}

/**
 * A captured listening position. The impulse response stays in the desktop
 * capture store; the engine only keeps the opaque handle plus the small
 * metrics/preview the wizard renders.
 */
export interface SurveyCapture {
  handle: string
  pointId: string
  label: string
  channel: SurveyChannel
  sampleRate: number
  preview: ResponsePoint[]
  peakDb: number | null
  levelDb: number | null
  directDelayMs: number | null
  snrDb: number | null
  rt60S: number | null
  driftPpm: number | null
  driftWarning: string | null
  clipped: boolean
}

export interface CaptureSummary {
  pointId: string
  channel?: SurveyChannel
  handle?: string
  accepted: boolean
  message: string
  sampleRate?: number
  preview?: ResponsePoint[]
  peakDb?: number
  levelDb?: number
  directDelayMs?: number | null
  snrDb?: number | null
  rt60S?: number | null
  driftPpm?: number | null
  driftWarning?: string | null
  clipped?: boolean
  tooQuiet?: boolean
  cancelled?: boolean
  warnings?: SurveyWarning[]
}

export interface SurveyPoint {
  id: string
  label: string
  x: number
  y: number
  captured: boolean
  skipped: boolean
  active: boolean
  /** Per-channel acceptance; `captured` is true only when every one is done. */
  channels?: Partial<Record<SurveyChannel, boolean>>
  note?: string
  restored?: boolean
  restoreError?: string
}

export interface SurveyDraft {
  version: 1
  id: string
  startedAt: number
  updatedAt: number
  name: string
  seat: string
  budget: SurveyBudgetId
  /** Quick or Detailed, chosen before the first step. Older drafts are Detailed. */
  flow: SurveyFlow
  micId: string
  orientation: 0 | 30 | 90
  setup: SurveySetup
  anchors: string[]
  points: SurveyPoint[]
  finishedEarly: boolean
  targetPreset: TargetPresetId
  targetValues: TargetValues
  correction: CorrectionSettings
  /** Calibration file imported during the survey through `room_mic_import`. */
  importedMic?: ImportedMicInfo | null
}

export interface CorrectionSettings {
  boostLfDb: number
  boostHfDb: number
  cutDb: number
  amount: number
  latency: 'minimum' | 'mixed' | 'linear'
  /** Apply a gain-only trim so the louder channel matches the quieter one. */
  matchLevel: boolean
  /** Null selects the recommended default from the measured arrival difference. */
  alignArrival: boolean | null
}

/** Compute the delay for the earlier speaker; null requests the recommended default. */
export function channelDelayFor(delay: number | null | undefined, enabled: boolean | null) {
  const valid = delay != null && Number.isFinite(delay) && Math.abs(delay) <= 20
  const active = valid && (enabled ?? (Math.abs(delay) > 0.1 && Math.abs(delay) < 20))
  return { left: active ? Math.max(0, -delay) : 0, right: active ? Math.max(0, delay) : 0 }
}

export interface SoundingMode {
  hz: number
  gainDb: number
  q: number
}

export interface SurveyRoomDeviation {
  rms20To200Db: number
  rms200To10kDb: number
  rms100To300Db: number
  maxAbsDb: number
}

export interface SurveyRoomCaps {
  maxBoostDb: number
  maxCutDb: number
  maxBands: number
  minHz: number
  maxHz: number
  nullDepthDb: number
  nullWidthOctaves: number
  maxQ: number
  /** Share of the measured-to-target difference to correct, 0.1–1 (default 1). */
  amount?: number
}

export interface SurveyRoomBand {
  hz: number
  gainDb: number
  q: number
  kind?: string
  channel?: 'left' | 'right' | 'both'
}

/** One capture's small summary carried by the analysis. */
export interface SurveyRoomCaptureRef {
  handle: string
  pointId: string
  label: string
  channel: SurveyChannel
  sampleRate: number
  directDelayMs: number | null
  snrDb: number | null
  rt60S: number | null
  levelDb: number
  clipped: boolean
  driftPpm: number | null
  driftWarning: string | null
}

/** Per-channel curve and match metrics from `nf-room`. */
export interface SurveyRoomChannelSummary {
  channel: string
  magnitude: ResponsePoint[]
  levelDb: number | null
  directDelayMs: number | null
  snrDb: number | null
  rt60S: number | null
  points: number
}

export interface SurveyRoomChannelAnalysis {
  left: SurveyRoomChannelSummary | null
  right: SurveyRoomChannelSummary | null
  levelMatchDb: number | null
  delayMatchMs: number | null
  positions: number
}

/** One designed channel. */
export interface SurveyRoomChannelDesign {
  channel: string
  bands: SurveyRoomBand[]
  measured: ResponsePoint[]
  target: ResponsePoint[]
  corrected: ResponsePoint[]
  correction: ResponsePoint[]
  deviationBefore: SurveyRoomDeviation
  deviationAfter: SurveyRoomDeviation
  gainTrimDb: number
  levelDb: number | null
  directDelayMs: number | null
}

export interface SurveyRoomChannelDesigns {
  left: SurveyRoomChannelDesign
  right: SurveyRoomChannelDesign
  levelMatchDb: number | null
  delayMatchMs: number | null
}

/** The `nf-room` analysis payload attached by the Tauri adapter. */
export interface SurveyRoomAnalysis {
  analysisId: string
  surveyId?: string
  captures?: SurveyRoomCaptureRef[]
  channels?: SurveyRoomChannelAnalysis | null
  kind: 'wav' | 'rew' | 'simulated' | string
  source: string
  sampleRate: number
  directDelaySamples: number | null
  directDelayMs: number | null
  direct: {
    peakIndex: number
    delaySamples: number
    onsetIndex: number
    peakDb: number
  } | null
  snrDb: number | null
  rt60: { t20S: number | null; t30S: number | null; rt60S: number | null } | null
  rt60Bands: Array<{
    centerHz: number
    t20S: number | null
    t30S: number | null
    rt60S: number | null
  }>
  magnitude: ResponsePoint[]
  modes: Array<{ hz: number; gainDb: number; q: number }>
  irAvailable: boolean
  notes: string[]
}

/** The `nf-room` design payload attached by the Tauri adapter. */
export interface SurveyRoomDesign {
  designId: string
  analysisId: string
  sampleRate: number
  bands: SurveyRoomBand[]
  preampDb: number
  measured: ResponsePoint[]
  target: ResponsePoint[]
  corrected: ResponsePoint[]
  correction: ResponsePoint[]
  deviationBefore: SurveyRoomDeviation
  deviationAfter: SurveyRoomDeviation
  caps: SurveyRoomCaps
  targetParams: { bassDb: number; tiltDbAt20k: number; trebleDb: number }
  channels?: SurveyRoomChannelDesigns | null
  channelDelayMs: { left: number; right: number }
  /** Room target the bands were designed toward; absent for the legacy curve. */
  roomTarget?: RoomTarget | null
  /** Whether the left/right level trim was designed in. */
  correctLevel?: boolean
}

export interface AnalysisResult {
  captured: number
  excluded: number
  active: number
  coverage: number
  uncertaintyHighDb: number
  rt60S: number
  modes: SoundingMode[]
  measuredLeft: ResponsePoint[]
  measuredRight: ResponsePoint[]
  average: ResponsePoint[]
  target: ResponsePoint[]
  overfitRisk: boolean
  /** Inter-channel match reported by the analysis, when both sides exist. */
  levelMatchDb?: number | null
  delayMatchMs?: number | null
  /** Present when the analysis came from the Tauri `nf-room` adapter. */
  room?: SurveyRoomAnalysis
}

export interface CorrectionDesign {
  bands: number
  latencyMs: number
  safetyGainDb: number
  maxBoostDb: number
  amount: number
  latency: 'minimum' | 'mixed' | 'linear'
  abstainedHz: [number, number] | null
  before: ResponsePoint[]
  after: ResponsePoint[]
  target: ResponsePoint[]
  /** Present when the design came from the Tauri `nf-room` adapter. */
  room?: SurveyRoomDesign
}

export interface VerificationRow {
  label: string
  before: string
  after: string
  state: 'pass' | 'marginal' | 'fail'
}

export interface VerificationResult {
  outcome: VerificationOutcome
  rmsBeforeDb: number
  rmsAfterDb: number
  spatialBeforeDb: number
  spatialAfterDb: number
  rt60S: number
  latencyMs: number
  clipping: string
  rows: VerificationRow[]
  note: string
  /** Measured curves from a live verification sweep, when available. */
  curves?: {
    before: ResponsePoint[]
    after: ResponsePoint[]
    target: ResponsePoint[]
    channels?: {
      left?: { before: ResponsePoint[]; after: ResponsePoint[]; target: ResponsePoint[] }
      right?: { before: ResponsePoint[]; after: ResponsePoint[]; target: ResponsePoint[] }
    }
  }
}

export interface SavedRoomProfile {
  version: 1
  name: string
  points: number
  activePoints: number
  verifiedAt: number
  rmsDb: number
  rt60S: number
  latencyMs: number
  safetyGainDb: number
  stale: boolean
  profileId?: string
  roomPath?: string
  analysisId?: string
  designId?: string
  /** Before / target / after from the design, for the Calibrate hub graph. */
  curves?: { before: ResponsePoint[]; target: ResponsePoint[]; after: ResponsePoint[] }
}

export interface LevelReading {
  state: LevelState
  levelDb: number
  noiseFloorDb: number
  snrDb: number
  clipping: string
  driftMs: number
  title: string
  fix: string
}

export interface SurveyState {
  status: SurveyStatus
  stepIndex: number
  busy: SurveyBusy
  progress: number
  level: LevelReading
  phone: PhoneState
  phoneCode: string
  draft: SurveyDraft
  analysis: AnalysisResult | null
  design: CorrectionDesign | null
  verification: VerificationResult | null
  verificationOutcome: VerificationOutcome
  savedProfile: SavedRoomProfile | null
  lastCapture: CaptureSummary | null
  error: string | null
  /** macOS microphone TCC state, refreshed by `loadDevices`. */
  permission: PermissionState
  permissionBusy: boolean
  inputs: MeasureInputDevice[]
  devicesBusy: boolean
  devicesError: string | null
  /** Live input dBFS while a level check or capture runs. */
  levelLive: number | null
}

export interface SurveyEngine {
  getState(): SurveyState
  subscribe(listener: (state: SurveyState) => void): () => void
  startSurvey(flow?: SurveyFlow): void
  resumeSurvey(): void
  /** Progressively enhanced on top of the existing engine contract. */
  loadDevices(): Promise<void>
  requestPermission(): Promise<void>
  setInput(uid: string): void
  importMic(text: string, fileName: string): Promise<boolean>
  cancelCapture(): Promise<void>
  retryPoint(id: string, channel?: SurveyChannel): Promise<void>
  exitSurvey(keepDraft: boolean): void
  goToStep(index: number): void
  next(): void
  back(): void
  setBudget(budget: SurveyBudgetId): void
  setSetup(patch: Partial<SurveySetup> & { name?: string; seat?: string }): void
  setMic(micId: string, orientation: 0 | 30 | 90): void
  setLevelState(state: LevelState): void
  checkLevel(): Promise<void>
  toggleAnchor(id: string): void
  testChirps(): void
  startCapturing(): void
  capturePoint(): Promise<void>
  pause(): void
  finishEarly(): void
  skipPoint(id: string): void
  togglePoint(id: string): void
  addPoints(): void
  analyze(): Promise<void>
  setTargetPreset(preset: TargetPresetId): void
  setTargetValues(values: TargetValues): void
  setCorrection(patch: Partial<CorrectionSettings>): void
  designCorrection(): Promise<void>
  togglePreview(active?: boolean): void
  saveProfile(): void | Promise<void>
  saveAndVerify(): void | Promise<void>
  /** Fill the survey with the offline simulated room pipeline. */
  startDemo(): Promise<void>
  verify(): Promise<void>
  setVerificationOutcome(outcome: VerificationOutcome): void
  acceptVerification(): void
  openPhone(): void
  pairPhone(): void
  failPhone(): void
  closePhone(): void
  dismissError(): void
  dispose(): void
}
