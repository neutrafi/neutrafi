/**
 * Speaker & room measurement: the 11-step state machine plus a mock `SurveyEngine`.
 *
 * The real measurement engine (`nf-room`) lands later. This module owns the
 * product state machine now so the UI, tests and the eventual Tauri bridge can
 * share one contract:
 *
 *   const engine = createMockSurveyEngine()
 *   engine.subscribe(render)
 *   engine.startSurvey()
 *   await engine.checkLevel()
 *
 * The engine is deliberately framework-free. `useSyncExternalStore` adapts it
 * to React; Vitest drives it directly. No audio is produced here and every
 * number below is a deterministic mock of the designed experience.
 */
import type { ResponsePoint } from '@/types'
import { ApiError } from '@/lib/api'
import {
  MOCK_INPUT_DEVICES,
  isLiveMeasurementAvailable,
  measureErrorCopy,
  normalizeMeasureError,
  type MeasureInputDevice,
} from '@/lib/measureApi'
import {
  DEFAULT_TARGET_VALUES,
  presetById,
  targetResponseDb,
  type TargetPresetId,
  type TargetValues,
} from '@/lib/target'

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
    id: 'umik-1',
    model: 'UMIK-1',
    serial: '7012345',
    orientation: 0,
    range: '10 Hz – 20 kHz',
    note: 'Serial-specific · default',
    serialSpecific: true,
  },
  {
    id: 'm30',
    model: 'Earthworks M30',
    serial: null,
    orientation: 0,
    range: '20 Hz – 20 kHz',
    note: 'Model average · not serial-specific',
    serialSpecific: false,
  },
  {
    id: 'native',
    model: 'Native mic response',
    serial: null,
    orientation: 0,
    range: 'Relative only',
    note: 'No calibration file',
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

export const STEP_INDEX: Record<SurveyStepId, number> = {
  setup: 0,
  mic: 1,
  level: 2,
  anchors: 3,
  points: 4,
  measure: 5,
  analyze: 6,
  target: 7,
  design: 8,
  apply: 9,
  verify: 10,
}

/** Steps Quick mode never shows: the defaults are applied for the person. */
const QUICK_SKIPPED: ReadonlyArray<number> = [
  STEP_INDEX.anchors,
  STEP_INDEX.points,
  STEP_INDEX.target,
  STEP_INDEX.design,
]
/** Steps that only matter when the microphone is an input on this Mac. */
const DEVICE_MIC_ONLY: ReadonlyArray<number> = [STEP_INDEX.mic, STEP_INDEX.level]

/** The step indexes the current flow walks through, in order. */
export function stepPath(draft: Pick<SurveyDraft, 'flow' | 'setup'>): number[] {
  return SURVEY_STEPS.map((_, index) => index).filter(
    (index) =>
      !(draft.flow === 'quick' && QUICK_SKIPPED.includes(index)) &&
      !(draft.setup.micSource === 'phone' && DEVICE_MIC_ONLY.includes(index)),
  )
}

export function nextStepIndex(state: SurveyState): number {
  const path = stepPath(state.draft)
  return path.find((index) => index > state.stepIndex) ?? state.stepIndex
}

export function previousStepIndex(state: SurveyState): number {
  const path = stepPath(state.draft)
  return [...path].reverse().find((index) => index < state.stepIndex) ?? state.stepIndex
}

/** Coarse phases shown in the header. Quick shows four, Detailed five. */
export interface SurveyPhase {
  id: string
  label: string
  steps: number[]
}

export function surveyPhases(flow: SurveyFlow): SurveyPhase[] {
  const s = STEP_INDEX
  return flow === 'quick'
    ? [
        { id: 'setup', label: 'Setup', steps: [s.setup, s.mic, s.level] },
        { id: 'measure', label: 'Measure', steps: [s.measure] },
        { id: 'review', label: 'Review & apply', steps: [s.analyze, s.apply] },
        { id: 'verify', label: 'Verify', steps: [s.verify] },
      ]
    : [
        { id: 'setup', label: 'Setup', steps: [s.setup, s.mic, s.level] },
        { id: 'measure', label: 'Measure', steps: [s.anchors, s.points, s.measure] },
        { id: 'review', label: 'Review', steps: [s.analyze, s.target, s.design] },
        { id: 'apply', label: 'Apply', steps: [s.apply] },
        { id: 'verify', label: 'Verify', steps: [s.verify] },
      ]
}

export function phaseIndexFor(flow: SurveyFlow, stepIndex: number): number {
  return Math.max(
    0,
    surveyPhases(flow).findIndex((phase) => phase.steps.includes(stepIndex)),
  )
}

const DRAFT_STORAGE_KEY = 'neutrafi.survey.draft.v1'
const PROFILE_STORAGE_KEY = 'neutrafi.survey.room-profile.v1'
const DRAFT_CLEARED_KEY = 'neutrafi.survey.draft-cleared.v1'
const MIN_POINTS = 3

const LEVEL_READINGS: Record<LevelState, LevelReading> = {
  'too-quiet': {
    state: 'too-quiet',
    levelDb: -51.4,
    noiseFloorDb: -68,
    snrDb: 16.6,
    clipping: 'none',
    driftMs: 0.4,
    title: 'The mic hears almost nothing.',
    fix: 'Raise the interface gain or choose another input.',
  },
  good: {
    state: 'good',
    levelDb: -18.2,
    noiseFloorDb: -64,
    snrDb: 46,
    clipping: 'none',
    driftMs: 0.3,
    title: 'Room is quiet enough.',
    fix: 'Keep the mic where the seat is.',
  },
  clipping: {
    state: 'clipping',
    levelDb: 0.4,
    noiseFloorDb: -62,
    snrDb: 62.4,
    clipping: '12 samples',
    driftMs: 0.4,
    title: 'The input is clipping.',
    fix: 'Lower the gain by 6 dB.',
  },
  noisy: {
    state: 'noisy',
    levelDb: -21.4,
    noiseFloorDb: -38,
    snrDb: 16.6,
    clipping: 'none',
    driftMs: 0.5,
    title: 'Noise is too high below 120 Hz.',
    fix: 'Pause HVAC or close the window.',
  },
}

function clamp(value: number, low: number, high: number): number {
  return Math.min(high, Math.max(low, value))
}

function makeId(): string {
  return `survey-${Date.now().toString(36)}`
}

function makePoints(budget: SurveyBudgetId): SurveyPoint[] {
  const positions: Array<[number, number, string]> = [
    [3.0, 2.76, 'Seat centre'],
    [2.05, 2.52, 'Left of seat'],
    [3.92, 2.58, 'Right of seat'],
    [2.32, 2.16, 'Front left'],
    [3.62, 2.1, 'Front right'],
    [2.2, 3.4, 'Back left'],
    [3.8, 3.42, 'Back right'],
    [3.0, 1.72, 'Front centre'],
    [3.0, 3.5, 'Back centre'],
    [1.55, 2.95, 'Far left'],
    [4.5, 2.98, 'Far right'],
    [2.4, 1.35, 'Front far left'],
    [3.6, 1.35, 'Front far right'],
    [2.4, 3.9, 'Rear far left'],
    [3.6, 3.9, 'Rear far right'],
  ]
  const count = BUDGET_BY_ID[budget].points
  return positions.slice(0, count).map(([x, y, note], index) => ({
    id: `p${index}`,
    label: String(index + 1),
    x,
    y,
    captured: false,
    skipped: false,
    active: true,
    channels: {},
    note,
  }))
}

export function createDraft(overrides: Partial<SurveyDraft> = {}): SurveyDraft {
  const now = Date.now()
  return {
    version: 1,
    id: makeId(),
    startedAt: now,
    updatedAt: now,
    name: 'Studio room',
    seat: 'Main seat',
    budget: 'standard',
    flow: 'detailed',
    micId: 'umik-1',
    orientation: 0,
    setup: {
      input: MOCK_INPUT_DEVICES[0].name,
      output: 'System output',
      inputUid: MOCK_INPUT_DEVICES[0].uid,
      outputUid: 'mock-system-output',
      outputChannels: 2,
      outputPair: 0,
      sampleRate: MOCK_INPUT_DEVICES[0].nominalSampleRate,
      inputChannels: MOCK_INPUT_DEVICES[0].inputChannels,
      channelMode: 'stereo',
      timing: 'loopback',
      timingTested: true,
      timingMessage: 'Reference heard on both channels · 3.1 ms',
    },
    anchors: ['left', 'right'],
    points: makePoints('standard'),
    finishedEarly: false,
    targetPreset: 'preference',
    targetValues: { ...DEFAULT_TARGET_VALUES },
    correction: {
      boostLfDb: 6,
      boostHfDb: 3,
      cutDb: -12,
      amount: 100,
      latency: 'minimum',
      matchLevel: false,
      alignArrival: null,
    },
    ...overrides,
  }
}

/**
 * A draft with captured sample points and the demo name. The Tauri adapter
 * uses it to drive the offline simulate -> analysis -> design pipeline.
 */
export function createDemoDraft(base: SurveyDraft = createDraft()): SurveyDraft {
  const points = base.points.map((point, index) => ({
    ...point,
    captured: index < Math.min(5, base.points.length),
    skipped: false,
    active: true,
  }))
  return {
    ...base,
    name: 'Demo room (simulated)',
    points,
    finishedEarly: false,
    setup: { ...base.setup, timingTested: true },
  }
}

/** Fill fields added after a draft was saved, so resume never blocks on `undefined`. */
export function normalizeDraft(draft: SurveyDraft): SurveyDraft {
  const base = createDraft()
  const savedSetup = (draft.setup ?? {}) as Partial<SurveySetup> & {
    channel?: 'L' | 'R' | 'stereo' | 'both'
  }
  const channelMode: SurveyChannelMode =
    savedSetup.channelMode === 'both' || savedSetup.channel === 'both' ? 'both' : 'stereo'
  return {
    ...base,
    ...draft,
    flow: draft.flow === 'quick' ? 'quick' : 'detailed',
    setup: {
      ...base.setup,
      ...savedSetup,
      inputUid: draft.setup?.inputUid ?? base.setup.inputUid,
      outputUid: draft.setup?.outputUid ?? base.setup.outputUid,
      sampleRate: draft.setup?.sampleRate ?? base.setup.sampleRate,
      inputChannels: draft.setup?.inputChannels ?? base.setup.inputChannels,
      outputChannels: draft.setup?.outputChannels ?? base.setup.outputChannels,
      outputPair: draft.setup?.outputPair ?? 0,
      channelMode,
    },
    points: (draft.points?.length ? draft.points : base.points).map((point) => ({
      ...point,
      channels: { ...(point.channels ?? {}) },
    })),
    targetValues: { ...base.targetValues, ...(draft.targetValues ?? {}) },
    correction: { ...base.correction, ...(draft.correction ?? {}) },
  }
}

/** Channels that must be captured at every position for the current setup. */
export function requiredChannels(state: SurveyState): SurveyChannel[] {
  return state.draft.setup.channelMode === 'both' ? ['both'] : ['left', 'right']
}

/** Human label for a capture channel. */
export function channelLabel(channel: SurveyChannel): string {
  switch (channel) {
    case 'left':
      return 'L'
    case 'right':
      return 'R'
    default:
      return 'Summed'
  }
}

/** Whether one position has accepted one channel. */
export function pointChannelDone(point: SurveyPoint, channel: SurveyChannel): boolean {
  if (point.channels?.[channel] === true) return true
  return channel === 'both' && point.captured
}

/** Whether every required channel is accepted at one position. */
export function pointChannelsComplete(state: SurveyState, point: SurveyPoint): boolean {
  return requiredChannels(state).every((channel) => pointChannelDone(point, channel))
}

/** Channel checklist for one position, in capture order. */
export function pointChannelState(
  state: SurveyState,
  point: SurveyPoint,
): Array<{ channel: SurveyChannel; done: boolean }> {
  return requiredChannels(state).map((channel) => ({
    channel,
    done: pointChannelDone(point, channel),
  }))
}

export function createInitialState(draft: SurveyDraft = createDraft()): SurveyState {
  draft = normalizeDraft(draft)
  return {
    status: 'idle',
    stepIndex: 0,
    busy: null,
    progress: 0,
    level: LEVEL_READINGS.good,
    phone: 'closed',
    phoneCode: '482 917',
    draft,
    analysis: null,
    design: null,
    verification: null,
    verificationOutcome: 'pass',
    savedProfile: null,
    lastCapture: null,
    error: null,
    // The browser preview starts usable; the desktop shell waits for the real
    // TCC status and Core Audio device list before Setup can continue.
    permission: isLiveMeasurementAvailable() ? 'unknown' : 'authorized',
    permissionBusy: false,
    inputs: isLiveMeasurementAvailable() ? [] : MOCK_INPUT_DEVICES.map((device) => ({ ...device })),
    devicesBusy: false,
    devicesError: null,
    levelLive: null,
  }
}

export function capturedPoints(state: SurveyState): SurveyPoint[] {
  return state.draft.points.filter((point) => point.captured)
}

export function activePoints(state: SurveyState): SurveyPoint[] {
  return state.draft.points.filter((point) => point.captured && point.active)
}

export function currentStep(state: SurveyState): (typeof SURVEY_STEPS)[number] {
  return SURVEY_STEPS[clamp(state.stepIndex, 0, SURVEY_STEPS.length - 1)]
}

export function suggestedPoint(state: SurveyState): SurveyPoint | null {
  return state.draft.points.find((point) => !point.captured && !point.skipped) ?? null
}

export function suggestionCopy(state: SurveyState): { title: string; reason: string } {
  const captured = capturedPoints(state).length
  const next = suggestedPoint(state)
  if (!next) {
    return {
      title: 'Coverage is enough',
      reason: 'Every suggested point is captured. Analyse the field model.',
    }
  }
  if (captured === 0) {
    return {
      title: 'Start at the seat.',
      reason: 'The first point is the reference and cannot be skipped.',
    }
  }
  return {
    title: `Move to ${next.note ?? `point ${next.label}`}.`,
    reason:
      captured < 4
        ? 'Least certain area · ±2.9 dB at 80–160 Hz'
        : 'Tightens 40–120 Hz without adding points elsewhere.',
  }
}

export function budgetProgress(state: SurveyState): {
  captured: number
  budget: number
  percent: number
} {
  const captured = capturedPoints(state).length
  const budget = BUDGET_BY_ID[state.draft.budget].points
  return { captured, budget, percent: clamp((captured / budget) * 100, 0, 100) }
}

export function continueHint(state: SurveyState): string | null {
  if (state.busy) return 'Working…'
  switch (currentStep(state).id) {
    case 'setup': {
      const phone = state.draft.setup.micSource === 'phone'
      if (!phone) {
        if (state.permissionBusy || state.devicesBusy) return 'Checking the audio devices…'
        if (state.permission !== 'authorized') {
          return 'Allow microphone access before continuing.'
        }
        if (state.devicesError) return state.devicesError
      }
      if (!state.draft.name.trim()) return 'Name the profile before continuing.'
      if (!phone && !state.draft.setup.inputUid) return 'Choose a microphone input.'
      if (!state.draft.setup.outputUid) return 'Choose a playback output.'
      if ((state.draft.setup.outputChannels ?? 0) < 2)
        return 'Choose an output with at least two channels.'
      if (
        !Number.isInteger(state.draft.setup.outputPair ?? 0) ||
        (state.draft.setup.outputPair ?? 0) < 0 ||
        (state.draft.setup.outputPair ?? 0) % 2 !== 0 ||
        (state.draft.setup.outputPair ?? 0) + 1 >= (state.draft.setup.outputChannels ?? 0)
      )
        return 'Choose a valid output channel pair.'
      if (!phone && !state.draft.setup.timingTested) return 'Test the timing reference first.'
      return null
    }
    case 'mic':
      if (!state.draft.setup.inputUid) return 'Choose a microphone input.'
      return state.draft.micId || state.draft.importedMic ? null : 'Choose a microphone file.'
    case 'level':
      return state.level.state === 'good' ? null : 'Get a good level before continuing.'
    case 'anchors':
      return state.draft.anchors.length >= 2 ? null : 'At least two reference points are needed.'
    case 'points':
      return null
    case 'measure':
      return capturedPoints(state).length >= MIN_POINTS ? null : 'At least 3 points are needed.'
    case 'analyze':
      return state.analysis && activePoints(state).length >= MIN_POINTS
        ? null
        : 'Add at least 3 active points to analyse.'
    case 'target':
      return null
    case 'design':
      return state.design ? null : 'Design the correction first.'
    case 'apply':
      return state.savedProfile ? null : 'Save the profile first.'
    case 'verify':
      return state.verification ? null : 'Run verification first.'
    default:
      return null
  }
}

export function canContinue(state: SurveyState): boolean {
  return continueHint(state) === null && state.stepIndex < SURVEY_STEPS.length - 1
}

export function canGoToStep(state: SurveyState, index: number): boolean {
  return index >= 0 && index <= state.stepIndex && index < SURVEY_STEPS.length
}

export function isPointsComplete(state: SurveyState): boolean {
  const { captured, budget } = budgetProgress(state)
  return captured >= budget
}

/** Frequencies used by every mock response chart. */
export const SURVEY_FREQUENCIES: ReadonlyArray<number> = Array.from({ length: 48 }, (_, index) =>
  Number((20 * 1000 ** (index / 47)).toFixed(2)),
)

function roomDeviation(hz: number, side = 0): number {
  const log = Math.log2(hz)
  const sideTilt = side === 0 ? 0.35 : side > 0 ? -0.5 : 0.7
  return (
    4.8 * Math.exp(-((log - Math.log2(70)) ** 2) / 2.1) -
    2.1 * Math.exp(-((log - Math.log2(420)) ** 2) / 1.6) +
    1.4 * Math.exp(-((log - Math.log2(2600)) ** 2) / 2.4) +
    sideTilt * Math.sin(log * 1.7)
  )
}

export function mockRoomCurve(
  kind:
    'measured-left' | 'measured-right' | 'average' | 'target' | 'corrected' | 'before' | 'after',
  values: TargetValues = DEFAULT_TARGET_VALUES,
): ResponsePoint[] {
  return SURVEY_FREQUENCIES.map((hz) => {
    const target = targetResponseDb(hz, values)
    const left = target + roomDeviation(hz, -1)
    const right = target + roomDeviation(hz, 1) + 0.4
    switch (kind) {
      case 'measured-left':
        return { hz, db: clamp(left, -17, 17) }
      case 'measured-right':
        return { hz, db: clamp(right, -17, 17) }
      case 'average':
        return { hz, db: clamp((left + right) / 2, -17, 17) }
      case 'before':
        return { hz, db: clamp((left + right) / 2, -17, 17) }
      case 'corrected':
      case 'after': {
        const average = (left + right) / 2
        const corrected = average - roomDeviation(hz, 0) * 0.78
        return { hz, db: clamp(corrected, -17, 17) }
      }
      case 'target':
      default:
        return { hz, db: target }
    }
  })
}

export function buildAnalysis(draft: SurveyDraft): AnalysisResult {
  const captured = draft.points.filter((point) => point.captured)
  const active = captured.filter((point) => point.active)
  const excluded = captured.length - active.length
  const coverage = clamp(0.26 + active.length * 0.085, 0.24, 0.94)
  const uncertaintyHighDb = clamp(2.6 - active.length * 0.19, 0.7, 2.8)
  return {
    captured: captured.length,
    excluded,
    active: active.length,
    coverage,
    uncertaintyHighDb,
    rt60S: 0.31,
    modes: [
      { hz: 58, gainDb: -8.3, q: 5.2 },
      { hz: 92, gainDb: -6.1, q: 4.6 },
      { hz: 141, gainDb: -3.8, q: 6.8 },
    ],
    measuredLeft: mockRoomCurve('measured-left', draft.targetValues),
    measuredRight: mockRoomCurve('measured-right', draft.targetValues),
    average: mockRoomCurve('average', draft.targetValues),
    target: mockRoomCurve('target', draft.targetValues),
    overfitRisk: active.length < 4,
  }
}

export function buildDesign(
  draft: SurveyDraft,
  analysis: AnalysisResult,
  targetValues: TargetValues = draft.targetValues,
): CorrectionDesign {
  const settings = draft.correction
  const amount = clamp(settings.amount, 0, 100)
  const bandCount = analysis.overfitRisk ? 10 : 14
  const safetyGainDb = -(
    4.5 +
    Math.max(0, settings.boostLfDb - 6) * 0.8 +
    Math.max(0, settings.boostHfDb - 3) * 0.5
  )
  return {
    bands: bandCount,
    latencyMs: settings.latency === 'minimum' ? 2.1 : settings.latency === 'mixed' ? 8.4 : 21.3,
    safetyGainDb: Number(safetyGainDb.toFixed(1)),
    maxBoostDb: Number((Math.min(settings.boostLfDb, 6.4) * 0.65).toFixed(1)),
    amount,
    latency: settings.latency,
    abstainedHz: analysis.overfitRisk ? [60, 90] : null,
    before: mockRoomCurve('before', targetValues),
    after: mockRoomCurve(amount >= 50 ? 'after' : 'before', targetValues),
    target: mockRoomCurve('target', targetValues),
  }
}

function interpolateCurve(points: ResponsePoint[], hz: number): number | null {
  if (points.length < 2 || !Number.isFinite(hz) || hz <= 0) return null
  const first = points[0]
  const last = points[points.length - 1]
  if (hz < first.hz || hz > last.hz) return null
  for (let index = 0; index < points.length; index += 1) {
    const point = points[index]
    if (Math.abs(point.hz - hz) < 1e-9) return point.db
    if (index > 0 && hz > points[index - 1].hz && hz < point.hz) {
      const left = points[index - 1]
      const span = Math.log(point.hz / left.hz)
      if (Math.abs(span) < 1e-9) return point.db
      const t = Math.log(hz / left.hz) / span
      return left.db + (point.db - left.db) * t
    }
  }
  return null
}

/** RMS deviation between a measured curve and the target, per band. */
export function curveDeviation(
  measured: ResponsePoint[],
  target: ResponsePoint[],
): SurveyRoomDeviation {
  const difference: number[] = []
  const frequencies: number[] = []
  for (const point of measured) {
    const reference = interpolateCurve(target, point.hz)
    if (reference === null) continue
    frequencies.push(point.hz)
    difference.push(point.db - reference)
  }
  const rms = (low: number, high: number) => {
    let sum = 0
    let count = 0
    frequencies.forEach((hz, index) => {
      if (hz >= low && hz <= high) {
        sum += difference[index] ** 2
        count += 1
      }
    })
    return count > 0 ? Math.sqrt(sum / count) : 0
  }
  return {
    rms20To200Db: rms(20, 200),
    rms200To10kDb: rms(200, 10_000),
    rms100To300Db: rms(100, 300),
    maxAbsDb: difference.reduce((peak, value) => Math.max(peak, Math.abs(value)), 0),
  }
}

/**
 * Browser-preview scorecard. The RMS and spatial numbers are designed
 * examples; latency and RT60 come from the saved design/analysis when the
 * caller has them, so the preview does not invent a second set of values.
 */
export function buildVerification(
  outcome: VerificationOutcome,
  baseline: { latencyMs?: number | null; rt60S?: number | null } = {},
): VerificationResult {
  const latency = baseline.latencyMs ?? null
  const rt60 = baseline.rt60S ?? null
  const latencyLabel = latency === null ? '—' : `${latency.toFixed(1)} ms`
  const pass = outcome === 'pass'
  const marginal = outcome === 'marginal'
  const rmsAfter = pass ? 1.4 : marginal ? 1.9 : 3.4
  const spatialAfter = pass ? 1.1 : marginal ? 1.3 : 1.8
  const note = pass
    ? 'Deviation is inside the ±2 dB window from 45 Hz to 16 kHz.'
    : marginal
      ? '80–160 Hz improved less than predicted (1.9 dB vs 1.2 dB).'
      : 'Verification is worse than before above 2 kHz. Keep the previous filter.'
  return {
    outcome,
    rmsBeforeDb: 2.8,
    rmsAfterDb: rmsAfter,
    spatialBeforeDb: 1.6,
    spatialAfterDb: spatialAfter,
    rt60S: rt60 ?? 0,
    latencyMs: latency ?? 0,
    clipping: 'none',
    note,
    rows: [
      {
        label: 'RMS deviation',
        before: '2.8 dB',
        after: `${rmsAfter.toFixed(1)} dB`,
        state: pass ? 'pass' : marginal ? 'marginal' : 'fail',
      },
      {
        label: 'Spatial variance',
        before: '1.6 dB',
        after: `${spatialAfter.toFixed(1)} dB`,
        state: pass ? 'pass' : marginal ? 'marginal' : 'fail',
      },
      {
        label: 'RT60',
        before: rt60 === null ? '—' : `${rt60.toFixed(2)} s`,
        after: 'not corrected',
        state: 'pass',
      },
      { label: 'Latency', before: latencyLabel, after: latencyLabel, state: 'pass' },
      { label: 'Clipping', before: 'none', after: 'none', state: 'pass' },
    ],
  }
}

function cloneDraft(draft: SurveyDraft): SurveyDraft {
  return {
    ...draft,
    setup: { ...draft.setup },
    anchors: [...draft.anchors],
    points: draft.points.map((point) => ({ ...point })),
    targetValues: { ...draft.targetValues },
    correction: { ...draft.correction },
  }
}

function makeProfile(state: SurveyState): SavedRoomProfile {
  const active = activePoints(state).length
  return {
    version: 1,
    name: state.draft.name.trim() || 'Studio room',
    points: capturedPoints(state).length,
    activePoints: active,
    verifiedAt: Date.now(),
    rmsDb: state.verification?.rmsAfterDb ?? 1.4,
    rt60S: state.analysis?.rt60S ?? 0.31,
    safetyGainDb: state.design?.safetyGainDb ?? -4.5,
    latencyMs: state.design?.latencyMs ?? 2.1,
    stale: false,
  }
}

/** Attach the design's before / target / after curves when the design has them. */
function withCurves(profile: SavedRoomProfile, design: CorrectionDesign | null): SavedRoomProfile {
  if (!design || design.before.length === 0 || design.after.length === 0) return profile
  return {
    ...profile,
    curves: { before: design.before, target: design.target, after: design.after },
  }
}

export type SurveyAction =
  | { type: 'start'; flow?: SurveyFlow }
  | { type: 'resume'; draft?: SurveyDraft | null }
  | {
      type: 'restored'
      captures: SurveyCapture[]
      failures: Array<{ position: string; channel: string; reason: string }>
    }
  | { type: 'exit'; keepDraft: boolean }
  | { type: 'goto'; index: number }
  | { type: 'next' }
  | { type: 'back' }
  | { type: 'setBudget'; budget: SurveyBudgetId }
  | { type: 'setSetup'; patch: Partial<SurveySetup> & { name?: string; seat?: string } }
  | { type: 'setMic'; micId: string; orientation: 0 | 30 | 90 }
  | { type: 'setLevel'; level: LevelState }
  | { type: 'levelReading'; reading: LevelReading }
  | { type: 'levelDone' }
  | { type: 'liveLevel'; levelDb: number | null }
  | { type: 'devicesLoading' }
  | {
      type: 'devicesLoaded'
      devices: MeasureInputDevice[]
      outputUid?: string | null
      outputChannels?: number
      permission?: PermissionState | null
    }
  | { type: 'devicesFailed'; message: string }
  | { type: 'permissionBusy' }
  | { type: 'permissionLoaded'; status: PermissionState }
  | { type: 'micImported'; mic: ImportedMicInfo }
  | { type: 'uncapturePoint'; id: string; channel?: SurveyChannel }
  | { type: 'toggleAnchor'; id: string }
  | { type: 'testChirps' }
  | { type: 'beginCapture' }
  | { type: 'captureProgress'; progress: number }
  | { type: 'captureDone'; summary?: CaptureSummary; pointId?: string }
  | {
      type: 'captureChannelDone'
      channel: SurveyChannel
      summary?: CaptureSummary
      pointId?: string
    }
  | { type: 'captureSettled'; summary?: CaptureSummary }
  | { type: 'captureFailed'; message: string; cancelled?: boolean; channel?: SurveyChannel }
  | { type: 'pause' }
  | { type: 'finishEarly' }
  | { type: 'skipPoint'; id: string }
  | { type: 'togglePoint'; id: string }
  | { type: 'addPoints' }
  | { type: 'analysisProgress'; progress: number }
  | { type: 'analysisDone'; analysis?: AnalysisResult }
  | { type: 'setTargetPreset'; preset: TargetPresetId }
  | { type: 'setTargetValues'; values: TargetValues }
  | { type: 'setCorrection'; patch: Partial<CorrectionSettings> }
  | { type: 'designProgress'; progress: number }
  | { type: 'designDone'; design?: CorrectionDesign }
  | { type: 'saveProfile'; saved?: SavedRoomProfile }
  | {
      type: 'demoLoaded'
      draft: SurveyDraft
      analysis: AnalysisResult
      design: CorrectionDesign | null
    }
  | { type: 'verifyProgress'; progress: number }
  | { type: 'verifyDone' }
  | { type: 'verificationMeasured'; verification: VerificationResult }
  | { type: 'setVerificationOutcome'; outcome: VerificationOutcome }
  | { type: 'acceptVerification' }
  | { type: 'phoneOpen' }
  | { type: 'phonePaired' }
  | { type: 'phoneFailed' }
  | { type: 'phoneClose' }
  | { type: 'busy'; busy: SurveyBusy; progress?: number }
  | { type: 'error'; message: string }
  | { type: 'dismissError' }

function withDraft(state: SurveyState, draft: SurveyDraft): SurveyState {
  return { ...state, draft: { ...draft, updatedAt: Date.now() } }
}

function jumpTo(state: SurveyState, index: number): SurveyState {
  const nextIndex = clamp(index, 0, SURVEY_STEPS.length - 1)
  return {
    ...state,
    stepIndex: nextIndex,
    busy: null,
    progress: 0,
    error: null,
    ...(nextIndex > STEP_INDEX.measure
      ? { lastCapture: state.lastCapture }
      : { lastCapture: null }),
  }
}

function normalizePermission(status: string): PermissionState {
  switch (status) {
    case 'authorized':
    case 'denied':
    case 'restricted':
    case 'notDetermined':
    case 'unknown':
      return status
    default:
      return 'unknown'
  }
}

function summaryFor(
  state: SurveyState,
  pointId: string,
  channel: SurveyChannel = 'left',
): CaptureSummary {
  const captured = state.draft.points.filter(
    (point) => point.captured || point.id === pointId,
  ).length
  return {
    pointId,
    channel,
    accepted: true,
    message: `Point ${captured} ${channelLabel(channel)} accepted`,
  }
}

export function surveyReducer(state: SurveyState, action: SurveyAction): SurveyState {
  switch (action.type) {
    case 'start': {
      const flow = action.flow ?? 'detailed'
      const budget: SurveyBudgetId = flow === 'quick' ? 'express' : 'standard'
      return {
        ...createInitialState(createDraft({ flow, budget, points: makePoints(budget) })),
        status: 'active',
        level: LEVEL_READINGS.good,
      }
    }
    case 'resume': {
      const draft = action.draft ?? createDraft()
      return {
        ...createInitialState(draft),
        status: 'active',
        stepIndex: clamp(
          draft.points.some(
            (point) =>
              point.captured ||
              Boolean(point.restoreError) ||
              Object.values(point.channels ?? {}).some(Boolean),
          )
            ? STEP_INDEX.measure
            : STEP_INDEX.setup,
          0,
          SURVEY_STEPS.length - 1,
        ),
      }
    }
    case 'restored': {
      const expected = requiredChannels(state)
      const points = state.draft.points.map((point) => {
        const channels: Partial<Record<SurveyChannel, boolean>> = {}
        let reason: string | undefined = point.restoreError
        let restored = false
        for (const channel of expected) {
          // A phone recording ("both") covers every required channel at its position.
          const capture = action.captures.find(
            (item) =>
              item.pointId === point.id && (item.channel === channel || item.channel === 'both'),
          )
          if (capture) {
            channels[channel] = true
            restored = true
            continue
          }
          if (!pointChannelDone(point, channel) && !(point.captured && !point.channels)) continue
          reason ??=
            action.failures.find(
              (failure) => failure.position === point.id && failure.channel === channel,
            )?.reason ?? 'recording is missing'
        }
        return {
          ...point,
          channels,
          captured: expected.every((channel) => channels[channel] === true),
          restored,
          restoreError: reason,
        }
      })
      return { ...withDraft(state, { ...state.draft, points }), busy: null, progress: 0 }
    }
    case 'exit':
      return {
        ...state,
        status: 'idle',
        busy: null,
        progress: 0,
        phone: 'closed',
        error: null,
        draft: action.keepDraft ? state.draft : createDraft(),
      }
    case 'goto': {
      if (!canGoToStep(state, action.index) || state.busy) return state
      return jumpTo(state, action.index)
    }
    case 'back':
      if (state.busy || state.stepIndex === 0) return state
      return jumpTo(state, previousStepIndex(state))
    case 'next': {
      if (!canContinue(state)) return state
      const step = currentStep(state).id
      if (step === 'verify') return state
      let nextIndex = nextStepIndex(state)
      if (step === 'points') {
        nextIndex = isPointsComplete(state) ? STEP_INDEX.analyze : STEP_INDEX.measure
      }
      if (step === 'measure' && capturedPoints(state).length < MIN_POINTS) {
        return { ...state, error: 'At least 3 points are needed.' }
      }
      if (step === 'measure') nextIndex = STEP_INDEX.analyze
      const nextState = jumpTo(state, nextIndex)
      if (nextIndex === STEP_INDEX.analyze) {
        return {
          ...nextState,
          analysis: null,
          design: null,
          verification: null,
          busy: 'analysis',
          progress: 0,
        }
      }
      return nextState
    }
    case 'setBudget': {
      if (state.busy) return state
      const points = makePoints(action.budget)
      return withDraft(
        { ...state, analysis: null, design: null, verification: null },
        { ...state.draft, budget: action.budget, points },
      )
    }
    case 'setSetup': {
      const { name, seat, ...setup } = action.patch
      const draft = {
        ...state.draft,
        name: name ?? state.draft.name,
        seat: seat ?? state.draft.seat,
        setup: { ...state.draft.setup, ...setup },
      }
      return withDraft(state, draft)
    }
    case 'setMic':
      return withDraft(state, {
        ...state.draft,
        micId: action.micId,
        orientation: action.orientation,
      })
    case 'setLevel':
      return { ...state, level: LEVEL_READINGS[action.level], levelLive: null, error: null }
    case 'levelReading':
      return {
        ...state,
        level: action.reading,
        levelLive: null,
        busy: null,
        progress: 100,
        error: null,
      }
    case 'liveLevel':
      return { ...state, levelLive: action.levelDb }
    case 'devicesLoading':
      return { ...state, devicesBusy: true, devicesError: null }
    case 'devicesLoaded': {
      const devices = action.devices
      if (devices.length === 0) {
        return {
          ...state,
          inputs: [],
          devicesBusy: false,
          devicesError:
            'No microphone inputs were found. Connect a measurement mic or interface and refresh.',
        }
      }
      const current = devices.find((device) => device.uid === state.draft.setup.inputUid)
      const selected = current ?? devices.find((device) => device.isDefault) ?? devices[0]
      const setup = current
        ? state.draft.setup
        : {
            ...state.draft.setup,
            input: selected.name,
            inputUid: selected.uid,
            sampleRate: Math.round(selected.nominalSampleRate),
            inputChannels: selected.inputChannels,
          }
      return {
        ...state,
        inputs: devices,
        devicesBusy: false,
        permissionBusy: false,
        devicesError: null,
        permission:
          action.permission ?? (state.permission === 'unknown' ? 'authorized' : state.permission),
        draft: {
          ...state.draft,
          setup: {
            ...setup,
            outputUid: action.outputUid || setup.outputUid,
            output: action.outputUid ? 'System output' : setup.output,
            outputChannels: action.outputChannels ?? setup.outputChannels,
            outputPair:
              Number.isInteger(setup.outputPair ?? 0) &&
              (setup.outputPair ?? 0) >= 0 &&
              (setup.outputPair ?? 0) % 2 === 0 &&
              (setup.outputPair ?? 0) + 1 < (action.outputChannels ?? setup.outputChannels ?? 0)
                ? setup.outputPair
                : 0,
          },
        },
      }
    }
    case 'devicesFailed':
      return {
        ...state,
        devicesBusy: false,
        devicesError: action.message,
      }
    case 'permissionBusy':
      return { ...state, permissionBusy: true, error: null }
    case 'permissionLoaded':
      return { ...state, permission: action.status, permissionBusy: false }
    case 'micImported':
      return withDraft(state, {
        ...state.draft,
        importedMic: action.mic,
        orientation: action.mic.orientation ?? state.draft.orientation,
        micId: 'imported',
      })
    case 'uncapturePoint': {
      const points = state.draft.points.map((point) => {
        if (point.id !== action.id) return point
        const channels = { ...(point.channels ?? {}) }
        if (action.channel) delete channels[action.channel]
        else for (const channel of requiredChannels(state)) delete channels[channel]
        return {
          ...point,
          captured: false,
          skipped: false,
          active: true,
          channels,
        }
      })
      return {
        ...withDraft(
          {
            ...state,
            analysis: null,
            design: null,
            verification: null,
            lastCapture: null,
            error: null,
          },
          { ...state.draft, points },
        ),
        busy: null,
        progress: 0,
        levelLive: null,
      }
    }
    case 'levelDone':
      return { ...state, level: LEVEL_READINGS.good, busy: null, progress: 100 }
    case 'toggleAnchor': {
      const anchors = state.draft.anchors.includes(action.id)
        ? state.draft.anchors.filter((id) => id !== action.id)
        : [...state.draft.anchors, action.id]
      return withDraft(state, { ...state.draft, anchors })
    }
    case 'testChirps':
      return {
        ...state,
        error:
          state.draft.anchors.length >= 2
            ? null
            : 'The mic didn’t hear both speakers. Check the input or move closer.',
      }
    case 'beginCapture':
      return { ...state, busy: 'capture', progress: 0, error: null, phone: 'closed' }
    case 'captureProgress':
      return { ...state, progress: clamp(action.progress, 0, 100) }
    case 'captureDone': {
      const target = action.pointId
        ? state.draft.points.find((point) => point.id === action.pointId)
        : suggestedPoint(state)
      if (!target) return { ...state, busy: null, progress: 0, levelLive: null }
      const channels: Partial<Record<SurveyChannel, boolean>> = {
        ...(target.channels ?? {}),
      }
      for (const channel of requiredChannels(state)) channels[channel] = true
      const points = state.draft.points.map((point) =>
        point.id === target.id
          ? {
              ...point,
              captured: true,
              skipped: false,
              channels,
              restored: false,
              restoreError: undefined,
            }
          : point,
      )
      const captured = points.filter((point) => point.captured).length
      const summary = action.summary ?? summaryFor(state, target.id)
      return {
        ...withDraft(
          {
            ...state,
            analysis: null,
            design: null,
            verification: null,
            lastCapture: {
              ...summary,
              pointId: target.id,
              accepted: true,
              message: summary.message || `Point ${captured} accepted`,
            },
          },
          { ...state.draft, points },
        ),
        busy: null,
        progress: 100,
        levelLive: null,
      }
    }
    case 'captureChannelDone': {
      const target = action.pointId
        ? state.draft.points.find((point) => point.id === action.pointId)
        : suggestedPoint(state)
      if (!target) return { ...state, busy: null, progress: 0, levelLive: null }
      const channels: Partial<Record<SurveyChannel, boolean>> = {
        ...(target.channels ?? {}),
        [action.channel]: true,
      }
      const complete = requiredChannels(state).every((channel) => channels[channel] === true)
      const points = state.draft.points.map((point) =>
        point.id === target.id
          ? {
              ...point,
              captured: complete,
              skipped: false,
              channels,
              restored: false,
              restoreError: complete ? undefined : point.restoreError,
            }
          : point,
      )
      const summary = action.summary ?? summaryFor(state, target.id, action.channel)
      return {
        ...withDraft(
          {
            ...state,
            analysis: null,
            design: null,
            verification: null,
            lastCapture: {
              ...summary,
              pointId: target.id,
              channel: action.channel,
              accepted: true,
              message:
                summary.message ||
                `${channelLabel(action.channel)} accepted · ${complete ? 'point complete' : 'measuring the other channel'}`,
            },
          },
          { ...state.draft, points },
        ),
        busy: complete ? null : 'capture',
        progress: complete ? 100 : state.progress,
        levelLive: null,
      }
    }
    case 'captureSettled':
      return {
        ...state,
        busy: null,
        progress: 100,
        levelLive: null,
        lastCapture: action.summary ?? state.lastCapture,
      }
    case 'captureFailed':
      return {
        ...state,
        busy: null,
        progress: 0,
        levelLive: null,
        error: action.message,
        lastCapture: {
          pointId: '',
          channel: action.channel,
          accepted: false,
          cancelled: action.cancelled ?? false,
          message: action.message,
        },
      }
    case 'pause':
      return { ...state, busy: null, progress: 0 }
    case 'finishEarly': {
      const captured = capturedPoints(state).length
      if (captured < MIN_POINTS) {
        return { ...state, error: 'At least 3 points are needed before finishing.' }
      }
      return {
        ...withDraft(state, { ...state.draft, finishedEarly: true }),
        stepIndex: STEP_INDEX.analyze,
        busy: 'analysis',
        progress: 0,
        analysis: null,
        design: null,
        verification: null,
        error: null,
      }
    }
    case 'skipPoint': {
      const points = state.draft.points.map((point) =>
        point.id === action.id && point.label !== '1'
          ? { ...point, skipped: true, captured: false }
          : point,
      )
      return {
        ...withDraft(state, { ...state.draft, points }),
        analysis: null,
        design: null,
        verification: null,
        error:
          action.id === state.draft.points[0]?.id ? 'The centre point cannot be skipped.' : null,
        lastCapture: null,
      }
    }
    case 'togglePoint': {
      const point = state.draft.points.find((candidate) => candidate.id === action.id)
      if (!point) return state
      const active = activePoints(state).length
      if (point.active && active <= MIN_POINTS) {
        return { ...state, error: 'At least 3 active points are needed.' }
      }
      const points = state.draft.points.map((candidate) =>
        candidate.id === action.id ? { ...candidate, active: !candidate.active } : candidate,
      )
      return {
        ...withDraft(
          { ...state, analysis: null, design: null, verification: null },
          {
            ...state.draft,
            points,
          },
        ),
        error: null,
      }
    }
    case 'addPoints':
      return {
        ...jumpTo(state, STEP_INDEX.points),
        analysis: null,
        design: null,
        verification: null,
      }
    case 'analysisProgress':
      return { ...state, busy: 'analysis', progress: clamp(action.progress, 0, 100) }
    case 'analysisDone':
      return {
        ...state,
        analysis: action.analysis ?? buildAnalysis(state.draft),
        busy: null,
        progress: 100,
      }
    case 'demoLoaded':
      return {
        ...state,
        status: 'active',
        stepIndex: STEP_INDEX.analyze,
        draft: { ...action.draft, updatedAt: Date.now() },
        analysis: action.analysis,
        design: action.design,
        busy: null,
        progress: 100,
        error: null,
      }
    case 'setTargetPreset': {
      const preset = presetById(action.preset)
      return withDraft(
        { ...state, design: null, verification: null },
        { ...state.draft, targetPreset: action.preset, targetValues: { ...preset.values } },
      )
    }
    case 'setTargetValues':
      return withDraft(
        { ...state, design: null, verification: null },
        { ...state.draft, targetValues: { ...action.values } },
      )
    case 'setCorrection':
      return withDraft(
        { ...state, design: null, verification: null },
        { ...state.draft, correction: { ...state.draft.correction, ...action.patch } },
      )
    case 'designProgress':
      return { ...state, busy: 'design', progress: clamp(action.progress, 0, 100) }
    case 'designDone': {
      const analysis = state.analysis ?? buildAnalysis(state.draft)
      return {
        ...state,
        analysis,
        design: action.design ?? buildDesign(state.draft, analysis),
        busy: null,
        progress: 100,
      }
    }
    case 'saveProfile':
      return {
        ...state,
        savedProfile: withCurves(action.saved ?? makeProfile(state), state.design),
        error: null,
        busy: null,
        progress: 100,
      }
    case 'verifyProgress':
      return { ...state, busy: 'verify', progress: clamp(action.progress, 0, 100) }
    case 'verifyDone':
      return {
        ...state,
        verification: buildVerification(state.verificationOutcome, {
          latencyMs: state.design?.latencyMs,
          rt60S: state.analysis?.rt60S,
        }),
        busy: null,
        progress: 100,
      }
    case 'verificationMeasured':
      return {
        ...state,
        verification: action.verification,
        verificationOutcome: action.verification.outcome,
        busy: null,
        progress: 100,
        levelLive: null,
        error: null,
      }
    case 'setVerificationOutcome':
      return { ...state, verificationOutcome: action.outcome, verification: null }
    case 'acceptVerification': {
      const verification =
        state.verification ??
        buildVerification(state.verificationOutcome, {
          latencyMs: state.design?.latencyMs,
          rt60S: state.analysis?.rt60S,
        })
      const profile = {
        ...(state.savedProfile ?? makeProfile({ ...state, verification })),
        verifiedAt: Date.now(),
        rmsDb: verification.rmsAfterDb,
        stale: verification.outcome === 'fail',
      }
      return {
        ...state,
        status: 'finished',
        verification,
        savedProfile: profile,
        busy: null,
      }
    }
    case 'phoneOpen':
      return { ...state, phone: 'waiting' }
    case 'phonePaired':
      return { ...state, phone: 'paired' }
    case 'phoneFailed':
      return { ...state, phone: 'failed' }
    case 'phoneClose':
      return { ...state, phone: 'closed' }
    case 'busy':
      return { ...state, busy: action.busy, progress: action.progress ?? state.progress }
    case 'error':
      return { ...state, error: action.message, busy: null }
    case 'dismissError':
      return { ...state, error: null }
    default:
      return state
  }
}

/* ------------------------------------------------------------------ */
/* localStorage (guarded)                                             */
/* ------------------------------------------------------------------ */

function readJson<T>(key: string): T | null {
  if (typeof window === 'undefined') return null
  try {
    const raw = window.localStorage.getItem(key)
    return raw ? (JSON.parse(raw) as T) : null
  } catch {
    return null
  }
}

function writeJson(key: string, value: unknown): void {
  if (typeof window === 'undefined') return
  try {
    window.localStorage.setItem(key, JSON.stringify(value))
  } catch {
    /* a disabled store never breaks the survey */
  }
}

export function loadSavedDraft(): SurveyDraft | null {
  const draft = readJson<SurveyDraft>(DRAFT_STORAGE_KEY)
  return draft?.version === 1 ? draft : null
}

export function clearSavedDraft(): void {
  if (typeof window === 'undefined') return
  try {
    window.localStorage.removeItem(DRAFT_STORAGE_KEY)
    window.localStorage.setItem(DRAFT_CLEARED_KEY, '1')
  } catch {
    /* ignore */
  }
}

/** True when the user finished or discarded the last measurement. */
export function wasDraftCleared(): boolean {
  if (typeof window === 'undefined') return false
  try {
    return window.localStorage.getItem(DRAFT_CLEARED_KEY) === '1'
  } catch {
    return false
  }
}

export function loadRoomProfile(): SavedRoomProfile | null {
  const profile = readJson<SavedRoomProfile>(PROFILE_STORAGE_KEY)
  return profile?.version === 1 ? profile : null
}

export function saveRoomProfile(profile: SavedRoomProfile): void {
  writeJson(PROFILE_STORAGE_KEY, profile)
}

export function clearRoomProfile(): void {
  if (typeof window === 'undefined') return
  try {
    window.localStorage.removeItem(PROFILE_STORAGE_KEY)
  } catch {
    /* ignore */
  }
}

export function formatAge(timestamp: number, now = Date.now()): string {
  const seconds = Math.max(0, Math.round((now - timestamp) / 1000))
  if (seconds < 60) return 'just now'
  const minutes = Math.round(seconds / 60)
  if (minutes < 60) return `${minutes} min ago`
  const hours = Math.round(minutes / 60)
  if (hours < 36) return `${hours} h ago`
  const days = Math.round(hours / 24)
  return `${days} days ago`
}

export interface SurveyProviderInput {
  draft: SurveyDraft
  analysis: AnalysisResult | null
  design: CorrectionDesign | null
  verification: VerificationResult | null
}

/**
 * Optional real-backend hooks. The mock engine falls back to its deterministic
 * builders when a hook is absent, so browser mode keeps working unchanged.
 */
export interface SurveyCaptureOutcome {
  capture: SurveyCapture | null
  summary: CaptureSummary
  analysisHint?: { directDelayMs: number | null; snrDb: number | null; rt60S: number | null }
}

export interface SurveyVerificationOutcome {
  verification: VerificationResult
}

export interface SurveyProviders {
  analyze?(
    draft: SurveyDraft,
    captures: SurveyCapture[],
  ): Promise<{ analysis: AnalysisResult; design?: CorrectionDesign | null }>
  design?(draft: SurveyDraft, analysis: AnalysisResult): Promise<CorrectionDesign>
  save?(input: SurveyProviderInput): Promise<SavedRoomProfile>
  demo?(
    draft: SurveyDraft,
  ): Promise<{ draft: SurveyDraft; analysis: AnalysisResult; design: CorrectionDesign | null }>
  restore?(draft: SurveyDraft): Promise<{
    restored: SurveyCapture[]
    failures: Array<{ position: string; channel: string; reason: string }>
  }>
  /** Live measurement hooks; absent in the plain mock engine. */
  listInputs?(): Promise<MeasureInputDevice[]>
  permission?(): Promise<{ status: string; authorized: boolean }>
  requestPermission?(): Promise<{ status: string; authorized: boolean }>
  defaultOutput?(): Promise<{ uid: string; outputChannels?: number } | null>
  levelCheck?(
    draft: SurveyDraft,
    onLevel?: (levelDb: number) => void,
    onProgress?: (progress: number) => void,
  ): Promise<LevelReading>
  capture?(
    draft: SurveyDraft,
    point: SurveyPoint,
    channel: SurveyChannel,
    onLevel?: (levelDb: number) => void,
    onProgress?: (progress: number) => void,
  ): Promise<SurveyCaptureOutcome>
  cancelCapture?(): Promise<void>
  /** Free the desktop-side IRs when the survey is cancelled or completed. */
  release?(draft: SurveyDraft): Promise<void>
  verify?(draft: SurveyDraft, design: CorrectionDesign | null): Promise<SurveyVerificationOutcome>
  importMic?(text: string, fileName: string): Promise<ImportedMicInfo>
}

export interface SurveyEngineOptions {
  tickMs?: number
  ticks?: number
  persist?: boolean
  initialDraft?: SurveyDraft | null
  providers?: SurveyProviders
}

/**
 * Deterministic mock implementation. Every simulated run advances a progress
 * value on a timer, then resolves into the same state the real engine will
 * produce. `tickMs` is injectable so tests stay fast.
 */
export function createMockSurveyEngine(options: SurveyEngineOptions = {}): SurveyEngine {
  const tickMs = Math.max(1, options.tickMs ?? 70)
  const ticks = Math.max(2, options.ticks ?? 10)
  const persist = options.persist ?? true
  const providers = options.providers
  let state = createInitialState(options.initialDraft ?? loadSavedDraft() ?? createDraft())
  const listeners = new Set<(state: SurveyState) => void>()
  let timer: ReturnType<typeof setInterval> | null = null
  let levelTimer: ReturnType<typeof setInterval> | null = null
  /** Captured IRs stay in memory: never persisted and never rendered raw. */
  const captures = new Map<string, SurveyCapture>()

  const emit = () => {
    for (const listener of listeners) listener(state)
  }
  const persistDraft = () => {
    if (!persist) return
    if (state.status === 'active') writeJson(DRAFT_STORAGE_KEY, state.draft)
  }
  const commit = (action: SurveyAction) => {
    state = surveyReducer(state, action)
    persistDraft()
    emit()
  }
  const clearTimer = () => {
    if (timer !== null) {
      clearInterval(timer)
      timer = null
    }
    if (levelTimer !== null) {
      clearInterval(levelTimer)
      levelTimer = null
    }
  }
  const run = (
    busy: Exclude<SurveyBusy, null>,
    done: () => void,
    progressAction: (progress: number) => SurveyAction,
  ) =>
    new Promise<void>((resolve) => {
      clearTimer()
      commit({ type: 'busy', busy, progress: 0 })
      let step = 0
      timer = setInterval(() => {
        step += 1
        const progress = Math.round((step / ticks) * 100)
        commit(progressAction(progress))
        if (step >= ticks) {
          clearTimer()
          done()
          emit()
          resolve()
        }
      }, tickMs)
    })
  const providerError = (error: unknown) => (error instanceof Error ? error.message : String(error))
  const runProvider = <T>(
    busy: Exclude<SurveyBusy, null>,
    task: () => Promise<T>,
    done: (value: T) => void,
  ) =>
    new Promise<void>((resolve) => {
      clearTimer()
      commit({ type: 'busy', busy, progress: 10 })
      void task()
        .then((value) => {
          done(value)
          emit()
          resolve()
        })
        .catch((error: unknown) => {
          commit({ type: 'error', message: providerError(error) })
          resolve()
        })
    })
  const analyzeWithProvider = () => {
    if (!providers?.analyze) {
      return run(
        'analysis',
        () => commit({ type: 'analysisDone' }),
        (progress) => ({ type: 'analysisProgress', progress }),
      )
    }
    return runProvider(
      'analysis',
      () => providers.analyze!(state.draft, Array.from(captures.values())),
      (result) => {
        commit({ type: 'analysisDone', analysis: result.analysis })
        if (result.design) commit({ type: 'designDone', design: result.design })
      },
    )
  }
  const autoAnalyze = () => {
    void analyzeWithProvider()
  }
  const persistSaved = (saved: SavedRoomProfile) => {
    commit({ type: 'saveProfile', saved })
    if (state.savedProfile) saveRoomProfile(state.savedProfile)
  }
  const saveWithProvider = () => {
    if (!providers?.save) {
      commit({ type: 'saveProfile' })
      if (state.savedProfile) saveRoomProfile(state.savedProfile)
      return
    }
    return runProvider(
      'save',
      () =>
        providers.save!({
          draft: state.draft,
          analysis: state.analysis,
          design: state.design,
          verification: state.verification,
        }),
      persistSaved,
    )
  }
  const runMeasured = <T>(
    busy: Exclude<SurveyBusy, null>,
    task: () => Promise<T>,
    done: (value: T) => void,
  ) =>
    new Promise<void>((resolve) => {
      clearTimer()
      commit({ type: 'busy', busy, progress: 5 })
      let progress = 5
      levelTimer = setInterval(() => {
        progress = Math.min(92, progress + 4)
        commit({ type: 'busy', busy, progress })
      }, 150)
      void task()
        .then((value) => {
          clearTimer()
          done(value)
          emit()
        })
        .catch((error: unknown) => {
          clearTimer()
          commit({ type: 'liveLevel', levelDb: null })
          commit({ type: 'error', message: measureErrorCopy(error) })
        })
        .finally(() => resolve())
    })
  const verifyRun = () => {
    if (!providers?.verify) {
      return run(
        'verify',
        () => commit({ type: 'verifyDone' }),
        (progress) => ({ type: 'verifyProgress', progress }),
      )
    }
    return runMeasured(
      'verify',
      () => providers.verify!(state.draft, state.design),
      (result) => commit({ type: 'verificationMeasured', verification: result.verification }),
    )
  }
  const levelTask = () => {
    if (!providers?.levelCheck) {
      return run(
        'level',
        () => commit({ type: 'levelDone' }),
        (progress) => ({ type: 'busy', busy: 'level', progress }),
      )
    }
    return runMeasured(
      'level',
      () => providers.levelCheck!(state.draft, (levelDb) => commit({ type: 'liveLevel', levelDb })),
      (reading) => commit({ type: 'levelReading', reading }),
    )
  }
  const captureKey = (pointId: string, channel: SurveyChannel) => `${pointId}:${channel}`
  /** Restore only recordings that actually survived on disk. */
  const restoreCaptures = () => {
    if (!providers?.restore) return
    const surveyId = state.draft.id
    commit({ type: 'busy', busy: 'capture' })
    void providers
      .restore(state.draft)
      .then((result) => {
        if (state.status !== 'active' || state.draft.id !== surveyId) return
        captures.clear()
        const accepted = result.restored.filter((capture) => {
          const point = state.draft.points.find((item) => item.id === capture.pointId)
          if (!point || capture.handle !== `${surveyId}/${capture.pointId}/${capture.channel}`) {
            return false
          }
          // The desktop has already picked the newest recording per position, so
          // a phone recording is accepted even when the draft never saved it.
          if (capture.channel === 'both') return true
          return (
            requiredChannels(state).includes(capture.channel) &&
            (pointChannelDone(point, capture.channel) || (point.captured && !point.channels))
          )
        })
        for (const capture of accepted)
          captures.set(captureKey(capture.pointId, capture.channel), capture)
        commit({ type: 'restored', captures: accepted, failures: result.failures })
      })
      .catch((error: unknown) => {
        if (state.status !== 'active' || state.draft.id !== surveyId) return
        const reason = providerError(error)
        const failures = state.draft.points.flatMap((point) =>
          requiredChannels(state)
            .filter(
              (channel) => pointChannelDone(point, channel) || (point.captured && !point.channels),
            )
            .map((channel) => ({ position: point.id, channel, reason })),
        )
        commit({ type: 'restored', captures: [], failures })
      })
  }
  const captureTask = (pointId?: string, onlyChannel?: SurveyChannel) => {
    const point = pointId
      ? (state.draft.points.find((candidate) => candidate.id === pointId) ?? null)
      : suggestedPoint(state)
    if (!point) return Promise.resolve()
    if (!providers?.capture) {
      return run(
        'capture',
        () => commit({ type: 'captureDone' }),
        (progress) => ({ type: 'captureProgress', progress }),
      )
    }
    const pending = requiredChannels(state).filter(
      (channel) => (!onlyChannel || channel === onlyChannel) && !pointChannelDone(point, channel),
    )
    if (pending.length === 0) return Promise.resolve()
    clearTimer()
    commit({ type: 'beginCapture' })
    commit({ type: 'liveLevel', levelDb: null })
    let progress = 0
    timer = setInterval(() => {
      progress = Math.min(95, progress + 4)
      commit({ type: 'captureProgress', progress })
    }, 150)
    return (async () => {
      let last: CaptureSummary | undefined
      for (let index = 0; index < pending.length; index += 1) {
        const channel = pending[index]
        const base = (index / pending.length) * 100
        const outcome = await providers.capture!(
          state.draft,
          point,
          channel,
          (levelDb) => commit({ type: 'liveLevel', levelDb }),
          (value) =>
            commit({
              type: 'captureProgress',
              progress: Math.max(
                progress,
                Math.min(99, Math.round(base + (value * 100) / pending.length)),
              ),
            }),
        )
        if (!outcome.capture) {
          throw new ApiError({
            code: 'measure.no_signal',
            message: `The ${channelLabel(channel)} sweep finished without a usable capture.`,
          })
        }
        captures.set(captureKey(point.id, channel), outcome.capture)
        last = outcome.summary
        commit({
          type: 'captureChannelDone',
          summary: outcome.summary,
          pointId: point.id,
          channel,
        })
      }
      clearTimer()
      const current = state.draft.points.find((candidate) => candidate.id === point.id)
      if (!current || !pointChannelsComplete(state, current)) {
        commit({ type: 'captureSettled', summary: last })
      }
    })().catch((error: unknown) => {
      clearTimer()
      const apiError = normalizeMeasureError(error)
      commit({
        type: 'captureFailed',
        message: measureErrorCopy(error),
        cancelled: apiError.code === 'measure.cancelled',
        channel: onlyChannel,
      })
    })
  }
  const loadDevicesTask = async () => {
    if (!providers?.listInputs && !providers?.permission) return
    commit({ type: 'devicesLoading' })
    commit({ type: 'permissionBusy' })
    try {
      const devices = providers.listInputs ? await providers.listInputs() : state.inputs
      const permission = providers.permission ? await providers.permission() : null
      const output = providers.defaultOutput
        ? await providers.defaultOutput().catch(() => null)
        : null
      commit({
        type: 'devicesLoaded',
        devices,
        outputUid: output?.uid ?? null,
        outputChannels: output?.outputChannels,
        permission: permission
          ? normalizePermission(permission.authorized ? 'authorized' : permission.status)
          : null,
      })
    } catch (error: unknown) {
      commit({ type: 'devicesFailed', message: measureErrorCopy(error) })
      commit({ type: 'permissionLoaded', status: 'unknown' })
    }
  }

  return {
    getState: () => state,
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    startSurvey(flow) {
      clearTimer()
      void providers?.release?.(state.draft).catch(() => undefined)
      captures.clear()
      clearSavedDraft()
      commit({ type: 'start', flow })
    },
    resumeSurvey() {
      clearTimer()
      captures.clear()
      commit({ type: 'resume', draft: options.initialDraft ?? loadSavedDraft() })
      restoreCaptures()
    },
    loadDevices: loadDevicesTask,
    async requestPermission() {
      if (!providers?.requestPermission) return
      commit({ type: 'permissionBusy' })
      try {
        const result = await providers.requestPermission()
        const status = normalizePermission(result.authorized ? 'authorized' : result.status)
        commit({ type: 'permissionLoaded', status })
        if (status === 'authorized') await loadDevicesTask()
        else {
          commit({
            type: 'error',
            message:
              'Microphone access was not granted. Open System Settings › Privacy & Security › Microphone and enable Neutrafi.',
          })
        }
      } catch (error: unknown) {
        commit({ type: 'permissionLoaded', status: 'denied' })
        commit({ type: 'error', message: measureErrorCopy(error) })
      }
    },
    setInput(uid) {
      const device = state.inputs.find((candidate) => candidate.uid === uid)
      if (!device) return
      commit({
        type: 'setSetup',
        patch: {
          input: device.name,
          inputUid: device.uid,
          sampleRate: Math.round(device.nominalSampleRate),
          inputChannels: device.inputChannels,
        },
      })
    },
    async importMic(text, fileName) {
      if (!providers?.importMic) return false
      try {
        const mic = await providers.importMic(text, fileName)
        commit({ type: 'micImported', mic })
        return true
      } catch (error: unknown) {
        commit({ type: 'error', message: normalizeMeasureError(error).message })
        return false
      }
    },
    async cancelCapture() {
      if (state.busy !== 'capture' && state.busy !== 'level' && state.busy !== 'verify') return
      if (providers?.cancelCapture) {
        await providers.cancelCapture().catch(() => undefined)
        return
      }
      clearTimer()
      commit({ type: 'pause' })
    },
    async retryPoint(id, channel) {
      if (state.busy) return
      const channels = channel ? [channel] : requiredChannels(state)
      for (const candidate of channels) captures.delete(captureKey(id, candidate))
      commit({ type: 'uncapturePoint', id, channel })
      if (state.stepIndex !== STEP_INDEX.measure) {
        if (!canGoToStep(state, STEP_INDEX.measure)) return
        commit({ type: 'goto', index: STEP_INDEX.measure })
      }
      await captureTask(id, channel)
    },
    async startDemo() {
      clearTimer()
      captures.clear()
      commit({ type: 'start' })
      if (providers?.demo) {
        await runProvider(
          'analysis',
          () => providers.demo!(state.draft),
          (result) =>
            commit({
              type: 'demoLoaded',
              draft: result.draft,
              analysis: result.analysis,
              design: result.design,
            }),
        )
        return
      }
      const draft = createDemoDraft(state.draft)
      const analysis = buildAnalysis(draft)
      commit({
        type: 'demoLoaded',
        draft,
        analysis,
        design: buildDesign(draft, analysis),
      })
    },
    exitSurvey(keepDraft) {
      clearTimer()
      if (state.busy === 'capture' || state.busy === 'level' || state.busy === 'verify') {
        void providers?.cancelCapture?.().catch(() => undefined)
      }
      // "Keep draft & exit" is a pause: keep the desktop IRs alive so the
      // survey can resume in this session. Discarding frees them immediately.
      if (!keepDraft) void providers?.release?.(state.draft).catch(() => undefined)
      captures.clear()
      commit({ type: 'exit', keepDraft })
      if (!keepDraft) clearSavedDraft()
    },
    goToStep(index) {
      commit({ type: 'goto', index })
    },
    next() {
      const before = state.stepIndex
      commit({ type: 'next' })
      if (state.stepIndex === before && state.error) return
      if (state.stepIndex === STEP_INDEX.analyze && state.busy === 'analysis' && !state.analysis) {
        autoAnalyze()
      }
    },
    back() {
      commit({ type: 'back' })
    },
    setBudget(budget) {
      captures.clear()
      commit({ type: 'setBudget', budget })
    },
    setSetup(patch) {
      commit({ type: 'setSetup', patch })
    },
    setMic(micId, orientation) {
      commit({ type: 'setMic', micId, orientation })
    },
    setLevelState(level) {
      commit({ type: 'setLevel', level })
    },
    checkLevel: levelTask,
    toggleAnchor(id) {
      commit({ type: 'toggleAnchor', id })
    },
    testChirps() {
      commit({ type: 'testChirps' })
    },
    startCapturing() {
      commit({ type: 'beginCapture' })
    },
    capturePoint: captureTask,
    pause() {
      clearTimer()
      commit({ type: 'pause' })
    },
    finishEarly() {
      commit({ type: 'finishEarly' })
      if (state.busy === 'analysis' && !state.analysis) autoAnalyze()
    },
    skipPoint(id) {
      captures.delete(id)
      commit({ type: 'skipPoint', id })
    },
    togglePoint(id) {
      commit({ type: 'togglePoint', id })
    },
    addPoints() {
      commit({ type: 'addPoints' })
    },
    analyze() {
      return analyzeWithProvider()
    },
    setTargetPreset(preset) {
      commit({ type: 'setTargetPreset', preset })
    },
    setTargetValues(values) {
      commit({ type: 'setTargetValues', values })
    },
    setCorrection(patch) {
      commit({ type: 'setCorrection', patch })
    },
    designCorrection() {
      if (!providers?.design) {
        return run(
          'design',
          () => commit({ type: 'designDone' }),
          (progress) => ({ type: 'designProgress', progress }),
        )
      }
      const analysis = state.analysis ?? buildAnalysis(state.draft)
      return runProvider(
        'design',
        () => providers.design!(state.draft, analysis),
        (design) => commit({ type: 'designDone', design }),
      )
    },
    togglePreview(active = true) {
      commit({
        type: 'error',
        message: active ? 'Preview only, not saved' : 'Preview stopped',
      })
    },
    saveProfile() {
      return saveWithProvider()
    },
    saveAndVerify() {
      if (!providers?.save) {
        commit({ type: 'saveProfile' })
        if (state.savedProfile) saveRoomProfile(state.savedProfile)
        commit({ type: 'next' })
        void verifyRun()
        return
      }
      return (async () => {
        await saveWithProvider()
        if (!state.savedProfile) return
        commit({ type: 'next' })
        await verifyRun()
      })()
    },
    verify: verifyRun,
    setVerificationOutcome(outcome) {
      commit({ type: 'setVerificationOutcome', outcome })
    },
    acceptVerification() {
      commit({ type: 'acceptVerification' })
      const profile = state.savedProfile
      if (profile) saveRoomProfile(profile)
      void providers?.release?.(state.draft).catch(() => undefined)
      captures.clear()
      clearSavedDraft()
    },
    openPhone() {
      commit({ type: 'phoneOpen' })
    },
    pairPhone() {
      commit({ type: 'phonePaired' })
    },
    failPhone() {
      commit({ type: 'phoneFailed' })
    },
    closePhone() {
      commit({ type: 'phoneClose' })
    },
    dismissError() {
      commit({ type: 'dismissError' })
    },
    dispose() {
      clearTimer()
      if (state.busy === 'capture' || state.busy === 'level' || state.busy === 'verify') {
        void providers?.cancelCapture?.().catch(() => undefined)
      }
      listeners.clear()
    },
  }
}

export { cloneDraft as cloneSurveyDraft }
export type { MeasureInputDevice } from '@/lib/measureApi'
