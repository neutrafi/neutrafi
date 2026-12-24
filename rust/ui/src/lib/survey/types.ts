import type { RoomConvergence } from '@/lib/roomApi'
import type { ResponsePoint, RoomTarget } from '@/types'
import type { LevelBands, MeasureInputDevice } from '@/lib/measureApi'
import type { TargetPresetId, TargetValues } from '@/lib/target'
import type { StrengthPreset } from '@/lib/strength'
import type { SavedRoomTarget } from '@/lib/roomTargets'
import type { OutputRoute } from '@/lib/outputsApi'

export const SURVEY_STEPS = [
  { id: 'setup', label: 'Setup', heading: 'Confirm your setup' },
  { id: 'speakers', label: 'Speakers', heading: 'Find your speakers' },
  { id: 'levels', label: 'Levels', heading: 'Set your levels' },
  { id: 'area', label: 'Area', heading: 'Where do you listen?' },
  { id: 'measure', label: 'Measure', heading: 'Measure' },
  { id: 'results', label: 'Results', heading: 'Results' },
  { id: 'target', label: 'Target', heading: 'Choose your target' },
  { id: 'strength', label: 'Strength', heading: 'Correction strength' },
  { id: 'listen', label: 'Listen', heading: 'Listen' },
  { id: 'apply', label: 'Apply', heading: 'Apply' },
] as const

export type SurveyStepId = (typeof SURVEY_STEPS)[number]['id']
type SurveyStatus = 'idle' | 'active' | 'finished'
export type SurveyBusy = 'level' | 'capture' | 'analysis' | 'design' | 'save' | 'verify' | null
/** Where the person listens; it sets the planned spot layout. */
export type SurveyArea = 'seat' | 'sofa'
/** Where the measurement microphone is: an input on this computer or the paired phone. */
export type MicSource = 'device' | 'phone'
export type LevelState = 'too-quiet' | 'good' | 'clipping' | 'noisy' | 'processed'
type PhoneState = 'closed' | 'waiting' | 'paired' | 'failed'
export type VerificationOutcome = 'pass' | 'marginal' | 'fail'
export type SurveyChannel = 'left' | 'right' | 'both'
export type SurveyChannelMode = 'stereo' | 'both'
export type TimingReference = 'loopback' | 'acoustic' | 'none'

export const SURVEY_AREAS: Record<SurveyArea, { label: string; summary: string }> = {
  seat: {
    label: 'Just my seat',
    summary: 'Best for one listener. Spots stay within about 40 cm of your head.',
  },
  sofa: {
    label: 'Whole sofa',
    summary: 'Best when several people listen. Spots spread across the sofa.',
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

/**
 * How the speaker check stands: still looking, both speakers found, or gone on
 * without locating (nothing was heard, or no clicks play).
 */
export type SpeakerCheck = 'pending' | 'found' | 'skipped'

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
  /** The grille check found left and right reversed on the pair; swaps it. */
  outputSwapped?: boolean
  /** `stereo` measures left then right; `both` measures the summed response. */
  channelMode: SurveyChannelMode
  timing: TimingReference
  /** `phone` skips the computer microphone and level steps; defaults to `device`. */
  micSource?: MicSource
  /** The paired phone that records, once it was the only one connected. */
  phoneId?: string
  /** The mic (`micKey`) the person measures without a calibration file, by choice. */
  flatMicFor?: string
  /** Another microphone was replaced by this one, whose calibration file is not known yet. */
  askMicFile?: boolean
  /**
   * Level of the test sound and of every sweep, in dBFS; -20 when absent.
   * It drops when a fixed-gain mic clips during the level check.
   */
  testLevelDbfs?: number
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
  /**
   * The whole file, so a resumed survey never depends on the microphone library.
   * Drafts saved before it was kept have none.
   */
  calibrationText?: string
}

interface SurveyWarning {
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
  /** Error code of a failed capture, e.g. `measure.clipped`. */
  code?: string
  warnings?: SurveyWarning[]
}

/** Why a finished capture is measured again. Never where the mic was. */
export type CaptureProblem = 'moved' | 'clipped' | 'noisy'

/** The spot whose capture was rejected, and how many times in a row. */
interface CaptureRetry {
  pointId: string
  label: string
  reason: CaptureProblem
  attempts: number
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
  /** The mic that measured the spot (an input's uid, or `phone`); absent in older drafts. */
  mic?: string
  note?: string
  restored?: boolean
  restoreError?: string
}

export interface SurveyDraft {
  version: 2
  id: string
  startedAt: number
  updatedAt: number
  name: string
  seat: string
  /** The listening area chosen in the area step; it sets the planned spots. */
  area: SurveyArea
  /** The step on screen when the draft was saved; resume starts from it. */
  step?: SurveyStepId
  micId: string
  orientation: 0 | 30 | 90
  setup: SurveySetup
  speakerCheck: SpeakerCheck
  points: SurveyPoint[]
  finishedEarly: boolean
  targetPreset: TargetPresetId
  targetValues: TargetValues
  /** Room target card, fine-tune and add-ons the design aims for. */
  roomTarget: RoomTarget
  /** "Compare with" on Target and Listen: a card id or `none`; absent picks the first other card. */
  compareTarget?: string
  /** Copy of the survey's seat anchor, so a resumed draft places the rings the same way. */
  seatAnchor?: { xM: number; yM: number } | null
  /** Name given to a custom target in the survey; saving adds it to the room's saved targets. */
  customTargetName?: string
  /** Targets named with Save as during the survey; Apply saves them in the new room profile. */
  savedTargets?: SavedRoomTarget[]
  correction: CorrectionSettings
  /** Calibration file imported during the survey through `room_mic_import`. */
  importedMic?: ImportedMicInfo | null
  /** Calibration files of the mics used before this one, by the `mic` of their spots. */
  earlierMics?: Record<string, ImportedMicInfo | null>
  /** The mic whose level was checked; another one is checked before it measures. */
  levelMic?: string
}

export interface CorrectionSettings {
  /** The preset the limits came from; Advanced edits keep it as the label. */
  strength: StrengthPreset
  boostLfDb: number
  boostHfDb: number
  cutDb: number
  amount: number
  /** Apply a gain-only trim so the louder channel matches the quieter one. */
  matchLevel: boolean
  /** Design up to 10 kHz with a phone that has no calibration file (warned). */
  fullRange?: boolean
  /** Custom design range in Hz; absent or null follows the microphone. */
  rangeHz?: { minHz: number; maxHz: number } | null
  /** Null selects the recommended default from the measured arrival difference. */
  alignArrival: boolean | null
}

/** Compute the delay for the earlier speaker; null requests the recommended default. */
export function channelDelayFor(delay: number | null | undefined, enabled: boolean | null) {
  const valid = delay != null && Number.isFinite(delay) && Math.abs(delay) <= 20
  const active = valid && (enabled ?? (Math.abs(delay) > 0.1 && Math.abs(delay) < 20))
  return { left: active ? Math.max(0, -delay) : 0, right: active ? Math.max(0, delay) : 0 }
}

interface SoundingMode {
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
  /** Narrow dips as ranges in Hz, which the design must not fill. */
  nulls?: Array<[number, number]>
  levelDb: number | null
  directDelayMs: number | null
  snrDb: number | null
  rt60S: number | null
  points: number
  /** Each position's curve; absent from analyses made before it existed. */
  spots?: SurveySpotCurve[]
}

/** One survey position's 1/6-octave magnitude. */
export interface SurveySpotCurve {
  pointId: string
  magnitude: ResponsePoint[]
}

export interface SurveyRoomChannelAnalysis {
  left: SurveyRoomChannelSummary | null
  right: SurveyRoomChannelSummary | null
  levelMatchDb: number | null
  delayMatchMs: number | null
  positions: number
}

/** One designed channel. */
interface SurveyRoomChannelDesign {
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

interface SurveyRoomChannelDesigns {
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
  /** The same for the whole curve; absent when each channel has its own. */
  nulls?: Array<[number, number]>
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
  /** Room target the bands were designed toward; absent for an imported correction. */
  roomTarget?: RoomTarget | null
  /** Whether the left/right level trim was designed in. */
  correctLevel?: boolean
  /** Largest fitted-vs-file difference, 20 Hz to 10 kHz, for a finished correction. */
  fitMaxErrorDb?: number | null
  /** The channel this was designed for, when the user chose one. */
  channelSelection?: string | null
  /** The main seat's own curves; absent for imports and rooms saved before spots were kept. */
  seat?: { pointId: string; left: ResponsePoint[] | null; right: ResponsePoint[] | null } | null
}

export interface AnalysisResult {
  captured: number
  excluded: number
  active: number
  rt60S: number | null
  modes: SoundingMode[]
  measuredLeft: ResponsePoint[]
  measuredRight: ResponsePoint[]
  /** Each spot's curve, left and right averaged, for the spread on the results graph. */
  spots?: SurveySpotCurve[]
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
  safetyGainDb: number
  maxBoostDb: number
  amount: number
  abstainedHz: [number, number] | null
  before: ResponsePoint[]
  after: ResponsePoint[]
  target: ResponsePoint[]
  /** Present when the design came from the Tauri `nf-room` adapter. */
  room?: SurveyRoomDesign
}

interface VerificationRow {
  label: string
  before: string
  after: string
  state: 'pass' | 'marginal' | 'fail'
}

/** What the main seat measures, both speakers together and each on its own. */
export interface SeatResponse {
  average: ResponsePoint[]
  left: ResponsePoint[] | null
  right: ResponsePoint[] | null
}

export interface VerificationResult {
  outcome: VerificationOutcome
  /** What "before" is: the filter this one replaced, or the room without one. */
  comparedWith: 'previous' | 'uncorrected'
  rmsBeforeDb: number
  rmsAfterDb: number
  spatialBeforeDb: number
  spatialAfterDb: number
  rt60S: number | null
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
  rmsDb: number | null
  rt60S: number | null
  safetyGainDb: number | null
  stale: boolean
  profileId?: string
  /** The output it was measured on; absent for the demo and older records. */
  output?: string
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
  bands?: LevelBands
  clipping: string
  driftMs: number
  title: string
  fix: string
}

/** Apply moved the sound to the measured channels, from this route or from channels 1 and 2. */
export interface SoundMove {
  from: OutputRoute | null
}

export interface SurveyState {
  status: SurveyStatus
  stepIndex: number
  busy: SurveyBusy
  progress: number
  /** The last measured level reading; null before a real check has run. */
  level: LevelReading | null
  /** True when the person chose to keep going on a noisy level or skip the check. */
  levelAccepted?: boolean
  phone: PhoneState
  phoneCode: string
  draft: SurveyDraft
  analysis: AnalysisResult | null
  design: CorrectionDesign | null
  verification: VerificationResult | null
  verificationOutcome: VerificationOutcome
  savedProfile: SavedRoomProfile | null
  soundMove?: SoundMove | null
  lastCapture: CaptureSummary | null
  error: string | null
  /** macOS microphone TCC state, refreshed by `loadDevices`. */
  permission: PermissionState
  permissionBusy: boolean
  inputs: MeasureInputDevice[]
  devicesBusy: boolean
  devicesError: string | null
  /** Raw backend text behind `error`; shown only while that message is up. */
  errorDetail?: { message: string; raw: string } | null
  /** The newest draft save failed, so the draft is not on disk yet. */
  draftSaveFailed?: boolean
  /** The chosen mic vanished: the survey waits for the person to confirm the replacement. */
  pendingInput?: { from: string; to: MeasureInputDevice } | null
  /** The chosen output vanished: `to.name` is empty when the device list does not name it. */
  pendingOutput?: { from: string; to: { uid: string; name: string; outputChannels: number } } | null
  /** Live input dBFS while a level check or capture runs. */
  levelLive: number | null
  /** The newest level check clipped a fixed-gain mic, so the test level was lowered. */
  levelLowered?: boolean
  /** Settle measure from the analysis run after the newest spot (Tauri only). */
  convergence?: RoomConvergence | null
  /** The blind test on the Listen step, while one runs. */
  blindTest?: BlindTestProgress | null
  /** Apply: the checked filter is kept and All set shows until Done. */
  accepted?: boolean
  /** This survey is the simulated demo room, which has no seat to verify. */
  demo?: boolean
  /** `changeDb` after each spot, oldest first, for the settle bars. */
  convergenceHistory?: Array<{ spots: number; changeDb: number }>
  /** The newest rejected capture; the measure step offers Retry or Skip after one auto retry. */
  retry?: CaptureRetry | null
  /**
   * The live dot when the seat was measured, grille-pair frame in metres. It
   * places the rings only and never reaches the analysis.
   */
  seatAnchor?: { xM: number; yM: number } | null
  /**
   * Refine: the saved room profile this survey adds spots to, and how many
   * of its spots were kept. Saving replaces that profile in place.
   * `roomTarget` is the target that room was last seen with.
   */
  refine?: { profileId: string; kept: number; roomTarget?: RoomTarget } | null
  /** Verify: the saved room profile this check measures at the seat. */
  verify?: { profileId: string } | null
}

/** How far the Listen step's blind test is; Apply waits until it is done or stopped. */
export interface BlindTestProgress {
  /** 1-based round shown to the person; equals `rounds` once done. */
  round: number
  rounds: number
  done: boolean
}

export interface SurveyEngine {
  getState(): SurveyState
  subscribe(listener: (state: SurveyState) => void): () => void
  startSurvey(): void
  resumeSurvey(): void
  /** Reopen a saved survey at Measure with its kept spots (`options.refine`). */
  refineSurvey(): void
  /** Open the two-step check for a saved room profile (`options.verify`). */
  startVerify(): void
  /** Progressively enhanced on top of the existing engine contract. */
  loadDevices(): Promise<void>
  requestPermission(): Promise<void>
  setInput(uid: string): void
  /** Use the replacement output the survey is waiting on. */
  confirmOutput(): void
  importMic(text: string, fileName: string): Promise<boolean>
  cancelCapture(): Promise<void>
  retryPoint(id: string, channel?: SurveyChannel): Promise<void>
  /**
   * Discard a spot's capture because the mic moved, clipped or heard too much
   * noise. The first rejection in a row measures the spot again at once.
   */
  rejectCapture(id: string, reason: CaptureProblem): Promise<void>
  /** Keep where the seat was measured, so the other rings sit around it. */
  setSeatAnchor(anchor: { xM: number; yM: number } | null): void
  exitSurvey(keepDraft: boolean): void
  goToStep(index: number): void
  next(): void
  back(): void
  setArea(area: SurveyArea): void
  setSetup(patch: Partial<SurveySetup> & { name?: string; seat?: string }): void
  /** Swap the survey's left and right output channels. */
  swapOutputChannels(): void
  setMic(micId: string, orientation: 0 | 30 | 90): void
  setLevelState(state: LevelState): void
  checkLevel(): Promise<void>
  setSpeakerCheck(check: SpeakerCheck): void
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
  /** `customName` is the name the custom target editor saved it under; other targets clear it. */
  setRoomTarget(target: RoomTarget, customName?: string): void
  /** Save the current target under a name in the draft, for the profile Apply creates. */
  saveTargetAs(name: string): Promise<void>
  setCompareTarget(choice: string): void
  setCorrection(patch: Partial<CorrectionSettings>): void
  designCorrection(): Promise<void>
  togglePreview(active?: boolean): void
  saveProfile(): Promise<void>
  /** Apply: `startAudio` runs first, because the check is heard through live audio. */
  saveAndVerify(startAudio?: () => Promise<void>): Promise<void>
  /** Fill the survey with the offline simulated room pipeline. */
  startDemo(): Promise<void>
  verify(startAudio?: () => Promise<void>): Promise<void>
  setVerificationOutcome(outcome: VerificationOutcome): void
  /** Keep the checked filter and show All set; the survey stays open until `finish`. */
  acceptVerification(): void
  /** Close the survey from All set. */
  finish(): void
  setBlindTest(progress: BlindTestProgress | null): void
  openPhone(): void
  pairPhone(): void
  failPhone(): void
  closePhone(): void
  dismissError(): void
  /** Keep the vanished mic chosen and stay paused until it is back. */
  keepInputWaiting(): void
  /** Keep the vanished output chosen and stay paused until it is back. */
  keepOutputWaiting(): void
  dispose(): void
}
