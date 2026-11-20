/**
 * Typed bridge for the Hardware check page. Every command is implemented in
 * `apps/desktop/src/diagnostics_commands.rs`; in a browser the mock backend in
 * `mock.ts` answers with the same shapes.
 */
import { invokeReal, isTauri } from './api'
import { mockInvoke } from './mock'

export type CheckStatus = 'pass' | 'fail' | 'skipped' | 'notRun'

export interface VolumeRow {
  levelPercent: number
  writable: boolean
  path: string
}

export interface DeviceRow {
  uid: string
  name: string
  kind: 'input' | 'output'
  transport: string
  inputChannels: number
  outputChannels: number
  nominalSampleRate: number
  availableSampleRates: number[]
  isDefault: boolean
  alive: boolean
  volume: VolumeRow | null
}

export interface VolumeProbe {
  status: CheckStatus
  detail: string
  originalPercent: number | null
  probePercent: number | null
  restoredPercent: number | null
}

export interface DevicesCheck {
  status: CheckStatus
  summary: string
  devices: DeviceRow[]
  volumeTest: VolumeProbe | null
}

export type SweepRoute = 'left' | 'right' | 'both'

export interface SweepOutcome {
  completed: boolean
  stopped: boolean
  channels: number[]
  levelDbfs: number
  durationMs: number
}

export interface ChannelArrival {
  directDelayMs: number
  loopbackDelayMs: number | null
  snrDb: number | null
  peakDbfs: number
  clipped: boolean
  tooQuiet: boolean
}

export interface LoopbackCheck {
  status: CheckStatus
  summary: string
  stopped: boolean
  left: ChannelArrival | null
  right: ChannelArrival | null
  latencyMs: number | null
  arrivalDifferenceMs: number | null
  warnings: string[]
}

export interface CrossfadeResult {
  completed: boolean
  settleMs: number
  maxError: number
}

export interface CorrectionCheck {
  status: CheckStatus
  summary: string
  enabled: boolean
  stageCount: number
  bypassEngaged: boolean
  bypassReleased: boolean
  channelDelayMs: [number, number]
  crossfadeCompleted: boolean
  crossfadeSettleMs: number
  crossfadeMaxError: number
}

export interface AppCandidate {
  identifier: string
  name: string
}

export interface AppExclusionCheck {
  status: CheckStatus
  summary: string
  supported: boolean
  identifier: string | null
  running: boolean
  processObjects: number
  liveTapRunning: boolean
  excludedInLiveTap: boolean
  candidates: AppCandidate[]
}

export interface SurveyCheck {
  status: CheckStatus
  summary: string
  samples: number
  restored: number
  restoreFailures: number
  sha256: string | null
  sha256Matches: boolean
  deleted: boolean
}

export interface PhoneLinkCheck {
  status: CheckStatus
  summary: string
  enabled: boolean
  running: boolean
  port: number | null
  mdns: boolean
  certificatePin: string | null
  pairedDevices: number
  /** Authenticated phone connections open right now. */
  connectedPhones: number
}

export interface ExportResult {
  markdownPath: string
  jsonPath: string
  overall: string
}

export interface CheckInput {
  id: string
  title: string
  status: CheckStatus
  summary: string
  answer?: string
  details?: unknown
}

export interface ReportPathSuggestion {
  path: string
}

function run<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  return isTauri ? invokeReal<T>(command, args) : mockInvoke<T>(command, args)
}

export const diagnosticsDevices = (writeTest: boolean) =>
  run<DevicesCheck>('diagnostics_devices', { writeTest })

export const diagnosticsPlaySweep = (request: {
  outputUid: string
  channels: number[]
  levelDbfs: number
}) => run<SweepOutcome>('diagnostics_play_sweep', { request })

export const diagnosticsStopAudio = () => run<boolean>('diagnostics_stop_audio')

export const diagnosticsLoopback = (request: {
  inputUid: string
  inputChannel: number
  outputUid: string
  leftChannel: number
  rightChannel: number
  loopbackChannel: number | null
  levelDbfs: number
}) => run<LoopbackCheck>('diagnostics_loopback', { request })

export const diagnosticsCorrection = () => run<CorrectionCheck>('diagnostics_correction')

export const diagnosticsAppExclusion = (identifier: string | null) =>
  run<AppExclusionCheck>('diagnostics_app_exclusion', { identifier })

export const diagnosticsSurveyRoundtrip = () => run<SurveyCheck>('diagnostics_survey_roundtrip')

export const diagnosticsPhoneLink = () => run<PhoneLinkCheck>('diagnostics_phone_link')

export const diagnosticsReportPath = () => run<ReportPathSuggestion>('diagnostics_report_path')

export const diagnosticsExportReport = (path: string, checks: CheckInput[]) =>
  run<ExportResult>('diagnostics_export_report', { path, checks })

/** Sweep level bounds, mirrored from the Rust validation. */
export const CHECK_LEVEL_MIN_DBFS = -60
export const CHECK_LEVEL_MAX_DBFS = -12
export const CHECK_LEVEL_DEFAULT_DBFS = -30
