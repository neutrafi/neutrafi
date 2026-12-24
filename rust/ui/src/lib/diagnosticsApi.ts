/**
 * Typed bridge for the Hardware check page. Every command is implemented in
 * `apps/desktop/src/diagnostics_commands.rs`; in a browser the mock backend in
 * `mock.ts` answers with the same shapes.
 */
import { call } from './api'

export type CheckStatus = 'pass' | 'fail' | 'skipped' | 'notRun'

interface VolumeRow {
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

interface VolumeProbe {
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

interface ChannelArrival {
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
  /** Right minus left. Null without a loopback reference channel. */
  arrivalDifferenceMs: number | null
  warnings: string[]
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
  hasPin: boolean
  pairedDevices: number
  /** Authenticated phone connections open right now. */
  connectedPhones: number
}

export interface ExportResult {
  /** The report zip that was written. */
  path: string
  overall: string
  /** Log files left out: not readable, or the oldest to keep the zip under GitHub's 25 MB limit. */
  leftOut: string[]
}

/** Audio dropout counts since launch. `counts` is null where the platform has no audio callbacks. */
export interface DropoutCount {
  /** Null on Linux, where the sound server does not report overloads. */
  overloads: number | null
  underruns: number
  panics: number
}

export interface DropoutStatus {
  available: boolean
  launchedAt: string
  counts: DropoutCount | null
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
  return call<T>(command, args)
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

export const diagnosticsDropouts = () => run<DropoutStatus>('diagnostics_dropouts')

/** Writes the report zip to `path`. With no check run, the zip holds a short report. */
export const diagnosticsExportReport = (path: string, checks: CheckInput[]) =>
  run<ExportResult>('diagnostics_export_report', { path, checks })

/** The newest crash report file name in the log folder, if any. */
export const diagnosticsPendingCrash = () => run<string | null>('diagnostics_pending_crash')

/** Opens the GitHub bug report form, prefilled from the redacted report. */
export const diagnosticsOpenBugReport = async (checks: CheckInput[]): Promise<void> => {
  const url = await run<string>('diagnostics_report_link', { checks })
  await call('host_open_url', { url })
}

/** Sweep level bounds, mirrored from the Rust validation. */
export const CHECK_LEVEL_MIN_DBFS = -60
export const CHECK_LEVEL_MAX_DBFS = -12
export const CHECK_LEVEL_DEFAULT_DBFS = -30
