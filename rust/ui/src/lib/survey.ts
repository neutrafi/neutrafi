/**
 * Speaker & room survey: the 11-step state machine plus a mock `SurveyEngine`.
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
export type SurveyBudgetId = 'quick' | 'standard' | 'thorough'
export type LevelState = 'too-quiet' | 'good' | 'clipping' | 'noisy'
export type PhoneState = 'closed' | 'waiting' | 'paired' | 'failed'
export type VerificationOutcome = 'pass' | 'marginal' | 'fail'
export type SurveyChannel = 'L' | 'R'
export type TimingReference = 'loopback' | 'acoustic' | 'none'

export const SURVEY_BUDGETS: ReadonlyArray<{
  id: SurveyBudgetId
  label: string
  points: number
  minutes: number
  note: string
}> = [
  {
    id: 'quick',
    label: 'Quick 5',
    points: 5,
    minutes: 4,
    note: 'Quick lowers confidence below 200 Hz.',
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
  quick: SURVEY_BUDGETS[0],
  standard: SURVEY_BUDGETS[1],
  thorough: SURVEY_BUDGETS[2],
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
  channel: SurveyChannel
  timing: TimingReference
  timingTested: boolean
  timingMessage: string
}

export interface SurveyPoint {
  id: string
  label: string
  x: number
  y: number
  captured: boolean
  skipped: boolean
  active: boolean
  note?: string
}

export interface SurveyDraft {
  version: 1
  id: string
  startedAt: number
  updatedAt: number
  name: string
  seat: string
  budget: SurveyBudgetId
  micId: string
  orientation: 0 | 30 | 90
  setup: SurveySetup
  anchors: string[]
  points: SurveyPoint[]
  finishedEarly: boolean
  targetPreset: TargetPresetId
  targetValues: TargetValues
  correction: CorrectionSettings
}

export interface CorrectionSettings {
  boostLfDb: number
  boostHfDb: number
  cutDb: number
  amount: number
  latency: 'minimum' | 'mixed' | 'linear'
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
}

/** The `nf-room` analysis payload attached by the Tauri adapter. */
export interface SurveyRoomAnalysis {
  analysisId: string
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
  lastCapture: { pointId: string; accepted: boolean; message: string } | null
  error: string | null
}

export interface SurveyEngine {
  getState(): SurveyState
  subscribe(listener: (state: SurveyState) => void): () => void
  startSurvey(): void
  resumeSurvey(): void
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
    micId: 'umik-1',
    orientation: 0,
    setup: {
      input: 'UMIK-1 · Input 1',
      output: 'Volt 2 · Output 1–2',
      channel: 'L',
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

export function createInitialState(draft: SurveyDraft = createDraft()): SurveyState {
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
    case 'setup':
      if (!state.draft.name.trim()) return 'Name the profile before continuing.'
      if (!state.draft.setup.input) return 'Connect a measurement microphone.'
      if (!state.draft.setup.output) return 'Choose a stereo output.'
      if (!state.draft.setup.timingTested) return 'Test the timing reference first.'
      return null
    case 'mic':
      return state.draft.micId ? null : 'Choose a microphone file.'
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

export function buildVerification(outcome: VerificationOutcome): VerificationResult {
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
    rt60S: 0.31,
    latencyMs: 2.1,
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
      { label: 'RT60', before: '0.31 s', after: 'not corrected', state: 'pass' },
      { label: 'Latency', before: '2.1 ms', after: '2.1 ms', state: 'pass' },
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

export type SurveyAction =
  | { type: 'start' }
  | { type: 'resume'; draft?: SurveyDraft | null }
  | { type: 'exit'; keepDraft: boolean }
  | { type: 'goto'; index: number }
  | { type: 'next' }
  | { type: 'back' }
  | { type: 'setBudget'; budget: SurveyBudgetId }
  | { type: 'setSetup'; patch: Partial<SurveySetup> & { name?: string; seat?: string } }
  | { type: 'setMic'; micId: string; orientation: 0 | 30 | 90 }
  | { type: 'setLevel'; level: LevelState }
  | { type: 'levelDone' }
  | { type: 'toggleAnchor'; id: string }
  | { type: 'testChirps' }
  | { type: 'beginCapture' }
  | { type: 'captureProgress'; progress: number }
  | { type: 'captureDone' }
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

export function surveyReducer(state: SurveyState, action: SurveyAction): SurveyState {
  switch (action.type) {
    case 'start':
      return {
        ...createInitialState(createDraft()),
        status: 'active',
        level: LEVEL_READINGS.good,
      }
    case 'resume': {
      const draft = action.draft ?? createDraft()
      return {
        ...createInitialState(draft),
        status: 'active',
        stepIndex: clamp(
          draft.points.filter((point) => point.captured).length > 0
            ? STEP_INDEX.points
            : STEP_INDEX.setup,
          0,
          SURVEY_STEPS.length - 1,
        ),
      }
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
      return jumpTo(state, state.stepIndex - 1)
    case 'next': {
      if (!canContinue(state)) return state
      const step = currentStep(state).id
      if (step === 'verify') return state
      let nextIndex = state.stepIndex + 1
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
      return { ...state, level: LEVEL_READINGS[action.level], error: null }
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
      const target = suggestedPoint(state)
      if (!target) return { ...state, busy: null, progress: 0 }
      const points = state.draft.points.map((point) =>
        point.id === target.id ? { ...point, captured: true, skipped: false } : point,
      )
      const captured = points.filter((point) => point.captured).length
      return {
        ...withDraft(
          {
            ...state,
            analysis: null,
            design: null,
            verification: null,
            lastCapture: {
              pointId: target.id,
              accepted: true,
              message: `Point ${captured} accepted · drift 0.4 ms · SNR 46 dB`,
            },
          },
          { ...state.draft, points },
        ),
        busy: null,
        progress: 100,
      }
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
        savedProfile: action.saved ?? makeProfile(state),
        error: null,
        busy: null,
        progress: 100,
      }
    case 'verifyProgress':
      return { ...state, busy: 'verify', progress: clamp(action.progress, 0, 100) }
    case 'verifyDone':
      return {
        ...state,
        verification: buildVerification(state.verificationOutcome),
        busy: null,
        progress: 100,
      }
    case 'setVerificationOutcome':
      return { ...state, verificationOutcome: action.outcome, verification: null }
    case 'acceptVerification': {
      const verification = state.verification ?? buildVerification(state.verificationOutcome)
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

/** True when the user finished or discarded the last survey. */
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
export interface SurveyProviders {
  analyze?(
    draft: SurveyDraft,
  ): Promise<{ analysis: AnalysisResult; design?: CorrectionDesign | null }>
  design?(draft: SurveyDraft, analysis: AnalysisResult): Promise<CorrectionDesign>
  save?(input: SurveyProviderInput): Promise<SavedRoomProfile>
  demo?(
    draft: SurveyDraft,
  ): Promise<{ draft: SurveyDraft; analysis: AnalysisResult; design: CorrectionDesign | null }>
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
      () => providers.analyze!(state.draft),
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
    saveRoomProfile(saved)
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
  const verifyRun = () =>
    run(
      'verify',
      () => commit({ type: 'verifyDone' }),
      (progress) => ({ type: 'verifyProgress', progress }),
    )

  return {
    getState: () => state,
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    startSurvey() {
      clearTimer()
      clearSavedDraft()
      commit({ type: 'start' })
    },
    resumeSurvey() {
      clearTimer()
      commit({ type: 'resume', draft: options.initialDraft ?? loadSavedDraft() })
    },
    async startDemo() {
      clearTimer()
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
    checkLevel() {
      return run(
        'level',
        () => commit({ type: 'levelDone' }),
        (progress) => ({ type: 'busy', busy: 'level', progress }),
      )
    },
    toggleAnchor(id) {
      commit({ type: 'toggleAnchor', id })
    },
    testChirps() {
      commit({ type: 'testChirps' })
    },
    startCapturing() {
      commit({ type: 'beginCapture' })
    },
    capturePoint() {
      return run(
        'capture',
        () => commit({ type: 'captureDone' }),
        (progress) => ({ type: 'captureProgress', progress }),
      )
    },
    pause() {
      clearTimer()
      commit({ type: 'pause' })
    },
    finishEarly() {
      commit({ type: 'finishEarly' })
      if (state.busy === 'analysis' && !state.analysis) autoAnalyze()
    },
    skipPoint(id) {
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
      listeners.clear()
    },
  }
}

export { cloneDraft as cloneSurveyDraft }
