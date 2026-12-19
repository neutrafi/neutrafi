import { appsCommands } from './apps'
import { outputsCommands } from './outputs'
import { roomCommands } from './room'
import { captureCommands } from './capture'
import { hostCommands } from './host'
import { volumeCommands } from './volume'
import { phoneCommands } from './phone'
import { trayCommands } from './tray'
import { measureCommands } from './measure'
import {
  approximateResponse,
  defaultBand,
  defaultSettings,
  responsePoints,
  suggestedPreamp,
} from '../eq'
import { DEFAULT_PROFILE_ID, profileSummary, seedProfiles } from '../profiles'
import { targetResponseDb } from '../target'
import type { PhoneCaptureRequest } from '../api'
import type { MeasureCapture, MeasureDone } from '../measureApi'
import { IDLE_CHECK, MAX_CHECK_OFFSET_DB, MIN_CHECK_OFFSET_DB, TRANSLATION_DEVICES } from '../check'
import {
  defaultUserConfig,
  MOCK_CONFIG_PATH,
  type ConfigProblem,
  type ConfigSnapshot,
  type UserConfig,
} from '../configTypes'
import type { ShortcutsState } from '../shortcutsApi'
import {
  FILTER_TYPES,
  GRAPHIC_FREQUENCIES,
  type AudioStatus,
  type CheckSettings,
  type CheckSnapshot,
  type EqImport,
  type EqLibraryDraft,
  type EqLibraryEntry,
  type CorrectionSettings,
  type CorrectionSnapshot,
  type FilterKind,
  type GlobalEq,
  type HeadphoneCorrection,
  type HeadphoneCorrectionKind,
  type ParametricBand,
  type Profile,
  type ProfileList,
  type RemoteDevice,
  type RemotePairing,
  type RemoteStatus,
  type RemoteSurveyCapture,
  type RemoteSurveyPoint,
  type RemoteSurveyResume,
  type RemoteSurveySnapshot,
  type RemoteSurveyStatus,
  type RemoteSurveySweep,
  type ResponsePoint,
  type TargetParams,
  type TargetShape,
  type UiState,
} from '../../types'

let settings = defaultSettings()
let audioRunning = false
let correctionFaulted = false
let profiles: Profile[] = seedProfiles()
let activeProfileId: string | null = DEFAULT_PROFILE_ID
let correction = initialCorrection()
/** Temporary Check override (check_commands.rs); never saved. */
let checkSettings: CheckSettings = IDLE_CHECK

const MOCK_REMOTE_PIN = 'sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08'
const MOCK_REMOTE_TOKEN = 'mock_pairing_token_0000000000000000000000000'
let remoteOn = false
let remoteError: string | null = null
let remotePairing: RemotePairing | null = null
let remoteDevices: RemoteDevice[] = seedRemoteDevices()
let remoteSurvey: RemoteSurveySnapshot | null = null
/** Draft whose phone link the mock desktop keeps after a survey stops. */
let mockSavedDraftId: string | null = null
let mockLinkExpired = false
/** Bumped by remote_survey_capture_cancel; a phone capture started earlier fails. */
let mockPhoneCaptureRun = 0
/** Profile files the preview "wrote" with profile_export, by path. */
let mockProfileFiles = new Map<string, string>()
// Browser-preview EQ library (desktop keeps these as JSON files).
let mockEqLibrary: EqLibraryEntry[] = []
let mockEqId = 0
// Browser preview simulates config.toml with localStorage so reloads keep it.
const MOCK_CONFIG_KEY = 'neutrafi.mock.config.v1'
let mockConfig: UserConfig | null = null
let mockConfigProblem: ConfigProblem | null = null
let mockShortcutErrors: Record<string, string> = {}
let mockLaunchAtLoginError: string | null = null

function cloneConfigValue<T>(value: T): T {
  return structuredClone(value)
}

function loadMockConfig(): UserConfig {
  if (mockConfig) return mockConfig
  const defaults = defaultUserConfig()
  try {
    const raw = window.localStorage.getItem(MOCK_CONFIG_KEY)
    if (raw) {
      const stored = JSON.parse(raw) as Partial<UserConfig>
      mockConfig = {
        ...defaults,
        ...stored,
        appearance: { ...defaults.appearance, ...stored.appearance },
        general: { ...defaults.general, ...stored.general },
        outputs: { ...defaults.outputs, ...stored.outputs },
        volume_keys: { ...defaults.volume_keys, ...stored.volume_keys },
        remote: { ...defaults.remote, ...stored.remote },
        apps: { ...defaults.apps, ...stored.apps },
        hud: { ...defaults.hud, ...stored.hud },
        window: { ...defaults.window, ...stored.window },
        shortcuts: { ...defaults.shortcuts, ...stored.shortcuts },
      }
      return mockConfig
    }
  } catch {
    // Unreadable preview config falls back to defaults.
  }
  mockConfig = defaults
  return mockConfig
}

function saveMockConfig(config: UserConfig): void {
  mockConfig = config
  try {
    window.localStorage.setItem(MOCK_CONFIG_KEY, JSON.stringify(config))
  } catch {
    // Storage unavailable: preview state lasts for this page only.
  }
}

function mockConfigSnapshot(): ConfigSnapshot {
  return {
    config: cloneConfigValue(loadMockConfig()),
    path: MOCK_CONFIG_PATH,
    error: mockConfigProblem ? { ...mockConfigProblem } : null,
    warnings: [],
  }
}

/** Test hook: make the preview's config file look invalid. */
export function mockSetConfigProblem(problem: ConfigProblem | null): void {
  mockConfigProblem = problem
}

/** Test hook: give one shortcut row a registration error in the preview. */
export function mockSetShortcutError(keys: string, error: string | null): void {
  if (error === null) delete mockShortcutErrors[keys]
  else mockShortcutErrors = { ...mockShortcutErrors, [keys]: error }
}

/** Test hook: make the preview's login item update fail. */
export function mockSetLaunchAtLoginError(error: string | null): void {
  mockLaunchAtLoginError = error
}

/** Test hook: simulate a listener start failure reported by remote_status. */
export function mockSetRemoteError(error: string | null): void {
  remoteError = error
}

const MOCK_SURVEY_POSITIONS: ReadonlyArray<{ xM: number; yM: number; note: string }> = [
  { xM: 3.0, yM: 2.76, note: 'Seat centre' },
  { xM: 2.05, yM: 2.52, note: 'Left of seat' },
  { xM: 3.92, yM: 2.58, note: 'Right of seat' },
  { xM: 2.32, yM: 2.16, note: 'Front left' },
  { xM: 3.62, yM: 2.1, note: 'Front right' },
  { xM: 2.2, yM: 3.4, note: 'Back left' },
  { xM: 3.8, yM: 3.42, note: 'Back right' },
  { xM: 3.0, yM: 1.72, note: 'Front centre' },
  { xM: 3.0, yM: 3.5, note: 'Back centre' },
  { xM: 1.55, yM: 2.95, note: 'Far left' },
  { xM: 4.5, yM: 2.98, note: 'Far right' },
  { xM: 2.4, yM: 1.35, note: 'Front far left' },
  { xM: 3.6, yM: 1.35, note: 'Front far right' },
  { xM: 2.4, yM: 3.9, note: 'Rear far left' },
  { xM: 3.6, yM: 3.9, note: 'Rear far right' },
]

const MOCK_SURVEY_SWEEP: RemoteSurveySweep = {
  startHz: 20,
  endHz: 20000,
  durationS: 4,
  fadeS: 0.01,
  sampleRateHz: 48000,
  tailMs: 1000,
}

function makeSurveyPoints(count: number): RemoteSurveyPoint[] {
  return MOCK_SURVEY_POSITIONS.slice(0, Math.min(15, Math.max(3, count))).map(
    (position, index) => ({
      id: `pt_${String(index + 1).padStart(3, '0')}`,
      label: String(index + 1),
      xM: position.xM,
      yM: position.yM,
      note: position.note,
      status: index === 0 ? 'current' : 'pending',
      captured: false,
      phase: index === 0 ? 'ready' : 'pending',
    }),
  )
}

function surveySnapshot(name: string, count: number): RemoteSurveySnapshot {
  const points = makeSurveyPoints(count)
  return {
    surveyId: `srv_browser_${Date.now().toString(36)}`,
    name,
    pointIndex: 1,
    pointCount: points.length,
    phoneJoined: false,
    completed: false,
    startedAtMs: Date.now(),
    sweep: { ...MOCK_SURVEY_SWEEP },
    points,
    captures: [],
  }
}

function remoteSurveyStatus(): RemoteSurveyStatus {
  return {
    active: remoteSurvey !== null,
    phoneConnected: remoteSurvey?.phoneJoined ?? false,
    survey: remoteSurvey ? clone(remoteSurvey) : undefined,
    pairing: currentRemotePairing() ?? undefined,
    remote: remoteStatus(),
  }
}

function startRemoteSurvey(
  name = 'Phone measurement',
  pointCount = 9,
  draftId?: string,
): RemoteSurveyStatus {
  if (!remoteOn) mockError('remote.disabled', 'Turn on Remote before starting a phone measurement.')
  if (!remoteSurvey) remoteSurvey = surveySnapshot(name, pointCount)
  if (draftId) mockSavedDraftId = draftId
  return remoteSurveyStatus()
}

/**
 * Reattach the saved phone measurement, as the desktop does after a restart. The
 * first position is restored as captured; the phone is still to reconnect.
 */
function resumeRemoteSurvey(draftId: string): RemoteSurveyResume {
  if (remoteSurvey && mockSavedDraftId === draftId) {
    return {
      status: remoteSurveyStatus(),
      restoredPositions: remoteSurvey.captures.length,
      restoreFailures: [],
    }
  }
  if (!mockSavedDraftId || mockSavedDraftId !== draftId) {
    mockError(
      'remote.survey.link_unknown',
      'No phone pairing was saved for this measurement on this desktop. Start a phone hand-off to pair a phone.',
    )
  }
  if (!remoteOn) mockError('remote.disabled', 'Turn on Remote to reconnect your phone.')
  if (mockLinkExpired) {
    mockError(
      'remote.survey.link_expired',
      "This survey's phone pairing expired after 30 days. Start a new phone hand-off from the calibration survey.",
    )
  }
  if (remoteSurvey) mockError('remote.survey.active', 'A room measurement is already active.')
  const survey = surveySnapshot('Phone measurement', 9)
  survey.surveyId = `srv_resumed_${survey.pointCount}`
  survey.resumed = true
  survey.joinRejection = null
  const first = survey.points[0]
  first.captured = true
  first.status = 'captured'
  first.phase = 'captured'
  first.capture = restoredCapture(first.id, survey.surveyId)
  survey.captures = [first.capture]
  survey.points[1].status = 'current'
  survey.points[1].phase = 'ready'
  survey.pointIndex = 2
  remoteSurvey = survey
  return {
    status: remoteSurveyStatus(),
    restoredPositions: 1,
    restoreFailures: [],
  }
}

function restoredCapture(pointId: string, surveyId: string): RemoteSurveyCapture {
  return {
    pointId,
    sampleCount: MOCK_SURVEY_SWEEP.durationS * 48000,
    sha256: '0'.repeat(64),
    snrDb: 42,
    directDelaySamples: 168,
    irPath: `room/${surveyId}/ir/${pointId}.wav`,
    irSha256: '1'.repeat(64),
    analysisId: 'analysis-browser-survey',
    driftPpm: 12,
    driftMs: 0.05,
    warning: undefined,
    playbackStartHostTimeNs: 42_000_000,
    capturedAtMs: Date.now(),
  }
}

function stopRemoteSurvey(): RemoteSurveyStatus {
  remoteSurvey = null
  return remoteSurveyStatus()
}

/** Browser-mock only: the phone reconnects to a resumed survey. */
export function simulateRemotePhoneReconnect(): void {
  if (!remoteSurvey) return
  remoteSurvey.phoneJoined = true
  remoteSurvey.joinRejection = null
}

/** Browser-mock only: the desktop refuses the reconnecting phone, with a reason. */
export function simulateRemotePhoneRejected(reason: string): void {
  if (!remoteSurvey) return
  remoteSurvey.phoneJoined = false
  remoteSurvey.joinRejection = reason
}

/** Browser-mock only: make the saved phone link look older than thirty days. */
export function simulateRemoteLinkExpired(expired: boolean): void {
  mockLinkExpired = expired
}

/** Browser-mock only: the joined phone drops off the network. */
export function simulateRemotePhoneLeave(): void {
  if (!remoteSurvey) return
  remoteSurvey.phoneJoined = false
  mockPhoneCaptureRun += 1
}

/**
 * The phone records one spot for the desktop, as remote_survey_capture does:
 * a stored capture in the `measure://done` shape, without takes.
 */
async function phoneCapture(request: PhoneCaptureRequest): Promise<MeasureDone> {
  if (!remoteSurvey?.phoneJoined) {
    mockError(
      'remote.capture.no_phone',
      'No phone is connected to this measurement. Open Calibrate on the phone and join.',
    )
  }
  const run = ++mockPhoneCaptureRun
  await new Promise((resolve) => setTimeout(resolve, 250))
  if (run !== mockPhoneCaptureRun) {
    if (!remoteSurvey?.phoneJoined) {
      mockError('remote.capture.phone_left', 'The phone left before it sent the recording.')
    }
    mockError('measure.cancelled', 'Measurement cancelled. Nothing was saved for this spot.')
  }
  const levelDb = request.channel === 'right' ? -26.2 : -24.4
  const capture: MeasureCapture = {
    handle: `${request.draftId}/${request.pointId}/${request.channel}`,
    surveyId: request.draftId,
    pointId: request.pointId,
    channel: request.channel,
    label: request.label,
    sampleRate: 48_000,
    samples: 21_601,
    peakDb: levelDb + 10,
    levelDb,
    snrDb: 38,
    rt60S: 0.34,
    directDelayMs: request.channel === 'right' ? 3.6 : 3.3,
    clipped: false,
    driftPpm: 12,
    driftWarning: null,
    preview: [20, 50, 100, 200, 500, 1_000, 2_000, 5_000, 10_000, 20_000].map((hz, index) => ({
      hz,
      db: Math.sin(index + (request.channel === 'right' ? 1 : 0)) * 4,
    })),
  }
  return {
    jobId: `phone-${capture.handle}`,
    sampleRate: 48_000,
    takes: [],
    capture,
    driftPpm: 12,
    driftSamples: 2.9,
    driftSpanSeconds: null,
    noiseFloorDbfs: null,
    peakDbfs: levelDb + 10,
    clipped: false,
    tooQuiet: false,
    warnings: [],
    bandSnr: { lowDb: 28, midDb: 34, highDb: 30, passes: true, bassFails: false },
  }
}

/** Browser-mock only: a phone joins the active survey. */
export function simulateRemotePhoneJoin(): void {
  if (!remoteSurvey) return
  remoteSurvey.phoneJoined = true
}

function seedRemoteDevices(): RemoteDevice[] {
  return [
    {
      id: 'dev_preview',
      label: 'Studio iPhone',
      pairedAt: '2026-11-18T10:00:00Z',
      lastSeenAt: '2026-11-18T10:05:00Z',
      connected: false,
    },
  ]
}

function correctionSnapshot(settings: CorrectionSettings, compareOffsetDb = 0): CorrectionSnapshot {
  let peakGainDb = 0
  let peakFrequencyHz = 0
  let stageCount = 0
  for (const band of settings.bands) {
    if (!band.enabled) continue
    stageCount += 1
    if (band.kind === 'peaking' || band.kind === 'lowShelf' || band.kind === 'highShelf') {
      if (band.gainDb > peakGainDb) {
        peakGainDb = band.gainDb
        peakFrequencyHz = band.frequencyHz
      }
    }
  }
  // Whole-chain automatic headroom (mirrors CorrectionSnapshot::headroom_db with
  // safety.autoGain on): the correction preamp plus the cut needed to cover the
  // largest boost. Zero when Correction is off, so toggling it moves the meter.
  const headroomDb = settings.enabled
    ? Math.min(0, Math.min(settings.preampDb, 0) - Math.max(0, peakGainDb))
    : 0
  return {
    settings,
    bypassed: false,
    compareOffsetDb,
    headroomDb,
    activeHeadroomDb: headroomDb,
    bypassHeadroomDb: 0,
    preampDb: Math.min(settings.preampDb, 0),
    peakGainDb,
    peakFrequencyHz,
    stageCount,
    sampleRate: 48000,
    // The browser mock does not model the Align arrival times delay.
    channelDelayMs: [0, 0],
  }
}

function correctionSettingsFromProfile(profile: Profile): CorrectionSettings {
  if (profile.correction.mode === 'none') {
    return { enabled: false, source: 'none', bands: [], preampDb: 0 }
  }
  if (profile.correction.mode === 'room') {
    return {
      enabled: true,
      source: 'room',
      bands: profile.correction.bands ?? [],
      preampDb: profile.correction.preampDb ?? 0,
    }
  }
  const correction = profile.correction
  if (correction.kind === 'parametric') {
    return {
      enabled: true,
      source: 'headphone',
      bands: correction.bands,
      preampDb: correction.preampDb,
    }
  }
  const points = correction.points
  const interpolate = (hz: number): number => {
    if (points.length === 0 || hz < points[0].hz || hz > points[points.length - 1].hz) return 0
    for (let index = 1; index < points.length; index += 1) {
      if (hz <= points[index].hz) {
        const low = points[index - 1]
        const high = points[index]
        const span = Math.log(high.hz / low.hz)
        if (Math.abs(span) < 1e-9) return high.db
        const t = Math.log(hz / low.hz) / span
        return low.db + (high.db - low.db) * t
      }
    }
    return points[points.length - 1].db
  }
  return {
    enabled: true,
    source: 'headphone',
    bands: GRAPHIC_FREQUENCIES.map((frequencyHz) => ({
      enabled: true,
      kind: 'peaking' as const,
      frequencyHz,
      gainDb: interpolate(frequencyHz),
      q: 1,
      channel: 'both' as const,
    })),
    preampDb: correction.preampDb,
  }
}

/** Correction state matching the active seed profile, as the desktop publishes on launch. */
function initialCorrection(): CorrectionSnapshot {
  const active = profiles.find((profile) => profile.id === activeProfileId)
  return correctionSnapshot(
    active
      ? correctionSettingsFromProfile(active)
      : { enabled: false, source: 'none', bands: [], preampDb: 0 },
  )
}

/** Reset all in-memory backend state (used by Vitest between cases). */
export function resetMockBackend(): void {
  settings = defaultSettings()
  audioRunning = false
  correctionFaulted = false
  profiles = seedProfiles()
  activeProfileId = DEFAULT_PROFILE_ID
  correction = initialCorrection()
  checkSettings = IDLE_CHECK
  remoteOn = false
  remoteError = null
  remotePairing = null
  remoteDevices = seedRemoteDevices()
  remoteSurvey = null
  diagnosticsVolume = 0.4
  mockSavedDraftId = null
  mockLinkExpired = false
  mockPhoneCaptureRun = 0
  mockProfileFiles = new Map()
  mockEqLibrary = []
  mockEqId = 0
  mockConfig = null
  mockConfigProblem = null
  mockShortcutErrors = {}
  mockLaunchAtLoginError = null
  try {
    window.localStorage.removeItem(MOCK_CONFIG_KEY)
  } catch {
    // Storage unavailable.
  }
}

/** Test hook: put a file where the preview's profile import can read it. */
export function mockWriteProfileFile(path: string, text: string): void {
  mockProfileFiles.set(path, text)
}

/** The preview's version of the desktop profile file checks. */
function readMockProfileFile(path: string): Profile {
  const text = mockProfileFiles.get(path)
  if (text === undefined)
    mockError('profile.import.invalid', 'Could not read the file: no such file.')
  let doc: Partial<Record<keyof Profile, unknown>>
  try {
    doc = JSON.parse(text) as typeof doc
  } catch {
    mockError('profile.import.invalid', 'This file is not a valid Neutrafi profile: invalid JSON.')
  }
  const version = doc.schemaVersion
  if (typeof version === 'number' && version > 1) {
    mockError(
      'profile.import.invalid',
      `This profile was saved by a newer version of Neutrafi (profile format ${version}; this version reads format 1). Update Neutrafi, then import it again.`,
    )
  }
  const named = (value: unknown) => typeof value === 'string' && value.trim() !== ''
  if (version !== 1 || doc.kind !== 'neutrafi.profile' || !named(doc.id) || !named(doc.name)) {
    mockError('profile.import.invalid', 'This file is not a valid Neutrafi profile.')
  }
  return doc as Profile
}

function currentRemotePairing(): RemotePairing | null {
  if (remotePairing && remotePairing.expiresAtMs <= Date.now()) remotePairing = null
  return remotePairing
}

/** Paired devices holding an open connection. The preview phone is "connected"
 *  while the simulated survey join is active. */
function liveDeviceIds(): string[] {
  return remoteOn && remoteSurvey?.phoneJoined ? remoteDevices.map((device) => device.id) : []
}

function remoteDeviceRows(): RemoteDevice[] {
  const live = liveDeviceIds()
  return clone(remoteDevices).map((device) => ({ ...device, connected: live.includes(device.id) }))
}

function remoteStatus(): RemoteStatus {
  if (!remoteOn) {
    return {
      enabled: false,
      running: false,
      desktopName: 'Studio Mac',
      mdns: false,
      connectedPhones: 0,
      connectedDeviceIds: [],
      ...(remoteError ? { error: remoteError } : {}),
    }
  }
  const live = liveDeviceIds()
  return {
    enabled: true,
    running: true,
    desktopName: 'Studio Mac',
    pin: MOCK_REMOTE_PIN,
    port: 47931,
    host: '192.168.1.24',
    path: '/v1',
    mdns: true,
    pairing: currentRemotePairing() ?? undefined,
    connectedPhones: live.length,
    connectedDeviceIds: live,
  }
}

function setMockRemotePreference(enabled: boolean): void {
  const next = loadMockConfig()
  next.remote = { ...next.remote, enabled }
  saveMockConfig(next)
}

function startRemotePairing(): RemotePairing {
  if (!remoteOn) mockError('remote.disabled', 'Turn on Remote before pairing a phone.')
  const expiresAtMs = Date.now() + 120_000
  const uri =
    `neutrafi://pair?v=1&host=192.168.1.24&port=47931` +
    `&fp=${encodeURIComponent(MOCK_REMOTE_PIN)}&token=${MOCK_REMOTE_TOKEN}` +
    `&name=Studio%20Mac`
  remotePairing = { code: '428137', uri, expiresAtMs, expiresInSec: 120 }
  return remotePairing
}

function state(): UiState {
  return {
    settings,
    suggestedPreampDb: suggestedPreamp(settings),
    sampleRate: 48000,
    response: responsePoints(settings),
    stageCount: settings.parametric.bands.filter((band) => band.enabled).length,
    bandCount: settings.parametric.bands.length,
    graphicBandCount: 10,
  }
}

function mockError(code: string, message: string, line?: number): never {
  throw { code, message, ...(line === undefined ? {} : { line }) }
}

function exportApo(value: GlobalEq): string {
  const lines: string[] = []
  if (Math.abs(value.preampDb) > 0.0001) lines.push(`Preamp: ${value.preampDb.toFixed(1)} dB`)
  lines.push(
    `GraphicEQ: ${value.graphic.bandsDb
      .map(
        (gain, index) =>
          `${[31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000][index]} ${gain.toFixed(1)}`,
      )
      .join('; ')}`,
  )
  for (const band of value.parametric.bands) {
    const type = FILTER_TYPES.find((item) => item.value === band.kind)?.label ?? 'PK'
    lines.push(
      `Filter: ${band.enabled ? 'ON' : 'OFF'} ${type} Fc ${band.frequencyHz.toFixed(0)} Hz` +
        `${band.gainDb ? ` Gain ${band.gainDb.toFixed(1)} dB` : ''} Q ${band.q.toFixed(2)}`,
    )
  }
  return `${lines.join('\n')}\n`
}

/** Test hook: the next status reports a correction fault until restart. */
export function mockSetCorrectionFault(faulted: boolean): void {
  correctionFaulted = faulted
}

function audioStatus(): AudioStatus {
  return audioRunning
    ? {
        running: true,
        sampleRate: 48000,
        bufferFrames: 256,
        message: 'Preview audio session active.',
        correctionFaulted,
      }
    : {
        running: false,
        sampleRate: 0,
        bufferFrames: 0,
        message: 'Preview only — mock audio session.',
      }
}

/** The preview plays no audio, so it reports no level match. */
function checkSnapshot(): CheckSnapshot {
  const settings = clone(checkSettings)
  return {
    settings,
    active: settings.mix !== 'stereo' || settings.offsetDb !== 0 || settings.device !== null,
    live: audioRunning,
    matchDb: 0,
  }
}

/** Mirrors the checks in check_commands.rs `compile`. */
function validateCheck(settings: CheckSettings | undefined): CheckSettings {
  if (!settings) mockError('check.invalid', 'missing check settings')
  const offset = settings.offsetDb
  if (!Number.isFinite(offset) || offset < MIN_CHECK_OFFSET_DB || offset > MAX_CHECK_OFFSET_DB) {
    mockError(
      'check.offset',
      `The level offset must be between ${MIN_CHECK_OFFSET_DB} and +${MAX_CHECK_OFFSET_DB} dB.`,
    )
  }
  const device = settings.device
  if (device?.kind === 'builtIn') {
    const known = TRANSLATION_DEVICES.some((d) => d.kind === 'built-in' && d.id === device.id)
    if (!known) mockError('check.device', `Unknown device \`${device.id}\`.`)
  }
  if (device?.kind === 'file') {
    try {
      parseMockApo(device.text)
    } catch (error) {
      mockError('check.file', error instanceof Error ? error.message : String(error))
    }
  }
  return clone(settings)
}

function parseMockApo(text: string): GlobalEq {
  if (!text.trim()) throw new Error('APO config is empty')
  const next = defaultSettings()
  let found = false
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.replace(/#.*/, '').trim()
    if (!line) continue
    const preamp = /^preamp:\s*(-?\d+(?:\.\d+)?)/i.exec(line)
    if (preamp) {
      next.preampDb = Math.max(-24, Math.min(24, Number(preamp[1])))
      found = true
      continue
    }
    const graphic = /^graphiceq:\s*(.+)$/i.exec(line)
    if (graphic) {
      for (const point of graphic[1].split(';')) {
        const [hzRaw, gainRaw] = point.trim().split(/\s+/)
        const hz = Number(hzRaw)
        const gain = Number(gainRaw)
        if (!Number.isFinite(hz) || !Number.isFinite(gain)) continue
        let nearest = 0
        for (let index = 1; index < GRAPHIC_FREQUENCIES.length; index += 1) {
          if (
            Math.abs(Math.log2(hz / GRAPHIC_FREQUENCIES[index])) <
            Math.abs(Math.log2(hz / GRAPHIC_FREQUENCIES[nearest]))
          ) {
            nearest = index
          }
        }
        next.graphic.bandsDb[nearest] = Math.max(-12, Math.min(12, gain))
      }
      found = true
      continue
    }
    const filter = /^filter\s*(?:\d+)?:\s*(on|off)?\s*(\w+)?(.*)$/i.exec(line)
    if (filter) {
      const type = (filter[2] ?? 'PK').toUpperCase()
      const kind =
        type === 'PEQ' || type === 'PK'
          ? 'peaking'
          : type === 'LS' || type === 'LSC'
            ? 'lowShelf'
            : type === 'HS' || type === 'HSC'
              ? 'highShelf'
              : type === 'LP' || type === 'LPQ'
                ? 'lowPass'
                : type === 'HP' || type === 'HPQ'
                  ? 'highPass'
                  : type === 'NO'
                    ? 'notch'
                    : type === 'BP'
                      ? 'bandPass'
                      : type === 'AP'
                        ? 'allPass'
                        : null
      if (!kind) throw new Error(`unsupported filter type ${type}`)
      const rest = filter[3] ?? ''
      const freq = /Fc\s+(\d+(?:\.\d+)?)/i.exec(rest)
      const gain = /Gain\s+(-?\d+(?:\.\d+)?)/i.exec(rest)
      const q = /Q\s+(\d+(?:\.\d+)?)/i.exec(rest)
      const band: ParametricBand = {
        enabled: filter[1]?.toLowerCase() !== 'off',
        kind,
        frequencyHz: freq ? Number(freq[1]) : 1000,
        gainDb: gain ? Number(gain[1]) : 0,
        q: q ? Number(q[1]) : 0.707,
        channel: 'both',
      }
      next.parametric.bands.push(band)
      found = true
    }
  }
  if (!found) throw new Error('No supported Equalizer APO commands found')
  return next
}

function clone<T>(value: T): T {
  return structuredClone(value)
}

function profileList(): ProfileList {
  const rows = profiles
    .map(profileSummary)
    .toSorted((left, right) =>
      left.name.localeCompare(right.name, undefined, { sensitivity: 'base' }),
    )
  return {
    profiles: rows,
    activeId: rows.some((row) => row.id === activeProfileId) ? activeProfileId : null,
  }
}

function findProfile(id: string): Profile {
  const profile = profiles.find((candidate) => candidate.id === id)
  if (!profile) mockError('profile.not_found', `profile \`${id}\` not found`)
  return profile
}

function fakeSha256(text: string): string {
  let hash = 0x811c9dc5
  let output = ''
  for (let round = 0; round < 8; round += 1) {
    for (let index = 0; index < text.length; index += 1) {
      hash ^= text.charCodeAt(index) ^ (round * 0x9e3779b9)
      hash = Math.imul(hash, 0x01000193) >>> 0
    }
    output += hash.toString(16).padStart(8, '0')
  }
  return output.slice(0, 64)
}

function parseHeadphoneCorrection(text: string, name: string): HeadphoneCorrection {
  if (!name.trim()) mockError('headphone.import', 'model name must not be empty')

  const bands: ParametricBand[] = []
  const points: ResponsePoint[] = []
  let preampDb = 0
  let hasFilter = false
  let hasGraphic = false
  let hasCsv = false

  const lines = text.split(/\r?\n/)
  lines.forEach((raw, index) => {
    const lineNumber = index + 1
    const line = raw.replace(/#.*/, '').trim()
    if (!line) return

    const preamp = /^preamp\s*:\s*(-?\d+(?:\.\d+)?)/i.exec(line)
    if (preamp) {
      preampDb = Math.max(-24, Math.min(0, Number(preamp[1])))
      return
    }

    const graphic = /^graphiceq\s*:\s*(.+)$/i.exec(line)
    if (graphic) {
      hasGraphic = true
      for (const rawPoint of graphic[1].split(';')) {
        const [hzRaw, gainRaw] = rawPoint.trim().split(/\s+/)
        const hz = Number(hzRaw)
        const gain = Number(gainRaw)
        if (!Number.isFinite(hz) || !Number.isFinite(gain) || hz <= 0) {
          mockError('headphone.import.line', 'invalid GraphicEQ point', lineNumber)
        }
        if (points.length > 0 && hz <= points[points.length - 1].hz) {
          mockError('headphone.import.line', 'frequencies must be strictly increasing', lineNumber)
        }
        if (gain < -12 || gain > 6) {
          mockError(
            'headphone.import.line',
            `gain ${gain} dB is outside the correction range -12..+6 dB`,
            lineNumber,
          )
        }
        points.push({ hz, db: gain })
      }
      return
    }

    if (/^filter\b/i.test(line)) {
      const match = /^filter\s*\d*\s*:\s*(on|off)?\s*([a-z]+)?(.*)$/i.exec(line)
      if (!match) mockError('headphone.import.line', 'malformed Filter line', lineNumber)
      hasFilter = true
      const type = (match[2] ?? '').toUpperCase()
      const kind =
        type === 'PK' || type === 'PEQ'
          ? 'peaking'
          : type === 'LS' || type === 'LSC'
            ? 'lowShelf'
            : type === 'HS' || type === 'HSC'
              ? 'highShelf'
              : type === 'LP'
                ? 'lowPass'
                : type === 'HP'
                  ? 'highPass'
                  : type === 'NO'
                    ? 'notch'
                    : type === 'BP'
                      ? 'bandPass'
                      : type === 'AP'
                        ? 'allPass'
                        : null
      if (!kind) {
        mockError(
          'headphone.import.line',
          `unsupported filter type ${type || '(missing)'}`,
          lineNumber,
        )
      }
      const rest = match[3] ?? ''
      const frequency = /fc\s+(-?\d+(?:\.\d+)?)/i.exec(rest)
      if (!frequency || Number(frequency[1]) <= 0) {
        mockError('headphone.import.line', 'missing or invalid Fc frequency', lineNumber)
      }
      const gain = /gain\s+(-?\d+(?:\.\d+)?)/i.exec(rest)
      const q = /q\s+(-?\d+(?:\.\d+)?)/i.exec(rest)
      const gainDb = gain ? Number(gain[1]) : 0
      if (gainDb < -12 || gainDb > 6) {
        mockError(
          'headphone.import.line',
          `gain ${gainDb} dB is outside the correction range -12..+6 dB`,
          lineNumber,
        )
      }
      bands.push({
        enabled: match[1]?.toLowerCase() !== 'off',
        kind,
        frequencyHz: Number(frequency[1]),
        gainDb,
        q: q ? Number(q[1]) : 0.707,
        channel: 'both',
      })
      return
    }

    const csv = line.split(/[,\s]+/).filter(Boolean)
    if (csv.length >= 2 && Number.isFinite(Number(csv[0])) && Number.isFinite(Number(csv[1]))) {
      hasCsv = true
      const hz = Number(csv[0])
      const db = Number(csv[1])
      if (points.length > 0 && hz <= points[points.length - 1].hz) {
        mockError('headphone.import.line', 'frequencies must be strictly increasing', lineNumber)
      }
      if (db < -12 || db > 6) {
        mockError(
          'headphone.import.line',
          `gain ${db} dB is outside the correction range -12..+6 dB`,
          lineNumber,
        )
      }
      points.push({ hz, db })
      return
    }

    mockError('headphone.import.line', 'unsupported command', lineNumber)
  })

  if (hasGraphic && hasFilter) {
    mockError('headphone.import', 'file mixes GraphicEQ and parametric Filter commands')
  }
  if (!hasFilter && !hasGraphic && !hasCsv) {
    mockError(
      'headphone.import',
      'unrecognized file: expected AutoEQ ParametricEQ, GraphicEQ, or two-column CSV/text',
    )
  }
  if (hasFilter) {
    if (bands.length === 0) mockError('headphone.import', 'no parametric bands found')
    return {
      modelName: name.trim(),
      source: 'imported file',
      fileSha256: fakeSha256(text),
      kind: 'parametric',
      bands,
      points: [],
      preampDb,
    }
  }
  if (points.length < 2) mockError('headphone.import', 'response table needs at least 2 points')
  return {
    modelName: name.trim(),
    source: 'imported file',
    fileSha256: fakeSha256(text),
    kind: (hasGraphic ? 'graphic' : 'response') as HeadphoneCorrectionKind,
    bands: [],
    points,
    preampDb,
  }
}

/** Short filter names the desktop's make_band also takes (lower case). */
const FILTER_SHORT_NAMES = new Map<string, FilterKind>([
  ['pk', 'peaking'],
  ['ls', 'lowShelf'],
  ['hs', 'highShelf'],
  ['lp', 'lowPass'],
  ['hp', 'highPass'],
  ['no', 'notch'],
  ['bp', 'bandPass'],
  ['ap', 'allPass'],
])

/** make_band: a default band of the named type; numbers not given keep the default. */
function mockMakeBand(args: Record<string, unknown>): ParametricBand {
  const name = String(args.typeName).toLowerCase()
  const kind =
    FILTER_TYPES.find((type) => type.value.toLowerCase() === name)?.value ??
    FILTER_SHORT_NAMES.get(name)
  // The desktop rejects an unknown name with this text as a plain string error.
  if (!kind) throw new Error(`unknown filter type ${name}`)
  const band = defaultBand()
  band.kind = kind
  if (typeof args.frequencyHz === 'number') band.frequencyHz = args.frequencyHz
  if (typeof args.gainDb === 'number') band.gainDb = args.gainDb
  if (typeof args.q === 'number') band.q = args.q
  return band
}

// Looked up at call time, so the domain modules may import this one back.
const domainCommandMaps = [
  appsCommands,
  outputsCommands,
  roomCommands,
  captureCommands,
  hostCommands,
  volumeCommands,
  phoneCommands,
  trayCommands,
  measureCommands,
]

const domainCommand = (command: string) =>
  domainCommandMaps.find((map) => Object.hasOwn(map, command))?.[command]

/** Every command the domain modules answer; the coverage test reads it. */
export const mockCommandNames = (): string[] => domainCommandMaps.flatMap((map) => Object.keys(map))

export async function mockInvoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const domain = domainCommand(command)
  if (domain) return (await domain(args ?? {})) as T
  switch (command) {
    case 'log_ui_error':
      // The browser preview has no log file; the report is dropped.
      return undefined as T
    case 'config_get':
      return mockConfigSnapshot() as T
    case 'config_set_section': {
      if (mockConfigProblem) {
        throw {
          code: mockConfigProblem.code,
          message: mockConfigProblem.message,
          ...(mockConfigProblem.line === undefined ? {} : { line: mockConfigProblem.line }),
        }
      }
      const section = String(args?.section ?? '')
      const value = args?.value as Record<string, unknown> | undefined
      if (!value || typeof value !== 'object') {
        mockError('config.invalid', `Invalid \`${section}\` section.`)
      }
      const next = cloneConfigValue(loadMockConfig())
      switch (section) {
        case 'appearance':
          next.appearance = {
            ...next.appearance,
            ...(value as unknown as UserConfig['appearance']),
          }
          break
        case 'general':
          next.general = { ...next.general, ...(value as unknown as UserConfig['general']) }
          break
        case 'outputs':
          next.outputs = { ...next.outputs, ...(value as unknown as UserConfig['outputs']) }
          break
        case 'volume_keys':
          next.volume_keys = {
            ...next.volume_keys,
            ...(value as unknown as UserConfig['volume_keys']),
          }
          break
        case 'remote':
          next.remote = { ...next.remote, ...(value as unknown as UserConfig['remote']) }
          break
        case 'apps':
          next.apps = { ...next.apps, ...(value as unknown as UserConfig['apps']) }
          break
        case 'hud':
          next.hud = { ...next.hud, ...(value as unknown as UserConfig['hud']) }
          break
        case 'window':
          next.window = { ...next.window, ...(value as unknown as UserConfig['window']) }
          break
        case 'shortcuts':
          next.shortcuts = { ...(value as unknown as UserConfig['shortcuts']) }
          break
        default:
          mockError('config.unknown_section', `Unknown config section \`${section}\`.`)
      }
      saveMockConfig(next)
      return mockConfigSnapshot() as T
    }
    case 'shortcuts_state': {
      const shortcuts = Object.entries(loadMockConfig().shortcuts)
        .toSorted(([left], [right]) => left.localeCompare(right))
        .map(([keys, command]) => ({
          keys,
          command,
          trigger: keys,
          error: mockShortcutErrors[keys] ?? null,
        }))
      return { supported: true, reason: null, shortcuts } as ShortcutsState as T
    }
    case 'shortcuts_pause':
      return undefined as T
    case 'launch_at_login_status':
      return {
        value: loadMockConfig().general.launch_at_login,
        error: mockLaunchAtLoginError,
      } as T
    case 'launch_at_login_set': {
      if (mockConfigProblem) {
        throw {
          code: mockConfigProblem.code,
          message: mockConfigProblem.message,
          ...(mockConfigProblem.line === undefined ? {} : { line: mockConfigProblem.line }),
        }
      }
      const enabled = Boolean(args?.enabled)
      const next = cloneConfigValue(loadMockConfig())
      next.general = { ...next.general, launch_at_login: enabled }
      saveMockConfig(next)
      return { value: enabled, error: mockLaunchAtLoginError } as T
    }
    case 'config_open':
      return undefined as T
    case 'get_state':
      return state() as T
    case 'set_settings': {
      const next = args?.settings
      // Test hook: lets e2e assert how often the apply API is hit.
      if (typeof window !== 'undefined') {
        const w = window as unknown as { __nfSetSettingsCalls?: number }
        w.__nfSetSettingsCalls = (w.__nfSetSettingsCalls ?? 0) + 1
      }
      if (next) settings = structuredClone(next as GlobalEq)
      return state() as T
    }
    case 'reset':
      settings = defaultSettings()
      return state() as T
    case 'export_apo':
      return exportApo(settings) as T
    case 'preview_response': {
      const frequencies = (args?.frequencies as number[] | undefined) ?? []
      return frequencies.map((hz) => approximateResponse(settings, hz)) as T
    }
    case 'make_band':
      return mockMakeBand(args ?? {}) as T
    case 'audio_status':
      return audioStatus() as T
    case 'start_audio':
      audioRunning = true
      return audioStatus() as T
    case 'restart_audio':
      audioRunning = true
      correctionFaulted = false
      return audioStatus() as T
    case 'stop_audio':
      audioRunning = false
      // The Check override ends with the session, as on the desktop.
      checkSettings = IDLE_CHECK
      return audioStatus() as T
    case 'check_get':
      return checkSnapshot() as T
    case 'check_set':
      checkSettings = validateCheck(args?.settings as CheckSettings | undefined)
      return checkSnapshot() as T
    case 'check_clear':
      checkSettings = IDLE_CHECK
      return checkSnapshot() as T
    case 'apply_apo':
      try {
        settings = parseMockApo(String(args?.text ?? ''))
      } catch (error) {
        mockError('eq.import.invalid', error instanceof Error ? error.message : String(error))
      }
      return state() as T
    case 'profile_list':
      return profileList() as T
    case 'profile_get':
      return clone(findProfile(String(args?.id ?? ''))) as T
    case 'profile_save': {
      const profile = args?.profile as Profile | undefined
      if (!profile) mockError('profile.invalid', 'missing profile document')
      const index = profiles.findIndex((candidate) => candidate.id === profile.id)
      const saved = clone(profile)
      if (index >= 0) profiles[index] = saved
      else profiles = [...profiles, saved]
      return clone(saved) as T
    }
    case 'profile_delete': {
      const id = String(args?.id ?? '')
      findProfile(id)
      profiles = profiles.filter((profile) => profile.id !== id)
      if (activeProfileId === id) {
        activeProfileId =
          profiles.find((profile) => profile.id === DEFAULT_PROFILE_ID)?.id ??
          profiles[0]?.id ??
          null
      }
      return profileList() as T
    }
    case 'profile_activate': {
      const id = String(args?.id ?? '')
      const profile = findProfile(id)
      activeProfileId = id
      return clone(profile) as T
    }
    case 'profile_export': {
      const profile = findProfile(String(args?.id ?? ''))
      mockProfileFiles.set(String(args?.path ?? ''), JSON.stringify(profile, null, 2))
      return undefined as T
    }
    case 'profile_import':
      return readMockProfileFile(String(args?.path ?? '')) as T
    case 'profile_create': {
      const profile = args?.profile as Profile | undefined
      if (!profile) mockError('profile.invalid', 'missing profile document')
      const id = profile.id.toLowerCase()
      if (profiles.some((candidate) => candidate.id.toLowerCase() === id)) {
        mockError('profile.exists', `a profile with id \`${profile.id}\` already exists`)
      }
      profiles = [...profiles, clone(profile)]
      return clone(profile) as T
    }
    case 'get_correction':
      return clone(correction) as T
    case 'set_correction': {
      const next = args?.settings as CorrectionSettings | undefined
      if (!next) mockError('correction.invalid', 'missing correction settings')
      correction = correctionSnapshot(clone(next), correction.compareOffsetDb)
      return clone(correction) as T
    }
    case 'correction_set_bypass': {
      correction = { ...correction, bypassed: Boolean(args?.bypassed) }
      return clone(correction) as T
    }
    case 'correction_set_compare_offset': {
      const raw = args?.offsetDb
      const offsetDb = typeof raw === 'number' ? raw : 0
      correction = { ...correction, compareOffsetDb: offsetDb }
      return clone(correction) as T
    }
    case 'correction_compare_offset_db': {
      const frequenciesHz = (args?.frequenciesHz as number[] | undefined) ?? []
      const beforeDb = (args?.beforeDb as number[] | undefined) ?? []
      const afterDb = (args?.afterDb as number[] | undefined) ?? []
      if (frequenciesHz.length !== beforeDb.length || frequenciesHz.length !== afterDb.length) {
        mockError('correction.compare_offset', 'frequency and response lengths differ')
      }
      const mean =
        beforeDb.reduce((sum, before, index) => sum + (afterDb[index] - before), 0) /
        beforeDb.length
      return (Math.round(mean * 10) / 10) as T
    }
    case 'correction_apply_profile': {
      const profile = findProfile(String(args?.id ?? ''))
      correction = correctionSnapshot(
        correctionSettingsFromProfile(profile),
        correction.compareOffsetDb,
      )
      return clone(correction) as T
    }
    case 'target_sample': {
      const params = (args?.params as TargetParams | undefined) ?? {
        bassDb: 6,
        tiltDbAt20k: -6,
        trebleDb: 0,
      }
      const shape = args?.shape as TargetShape | undefined
      const points = (args?.points as number[] | undefined) ?? []
      const values = {
        bassDb: params.bassDb,
        tiltDb: params.tiltDbAt20k,
        trebleDb: params.trebleDb,
        earGainDb: shape?.earGainDb ?? 4,
      }
      return points.map((hz) => targetResponseDb(hz, values)) as T
    }
    case 'headphone_import':
      return mockError(
        'headphone.import.unsupported',
        'File-path import is only available in the desktop app; use text import.',
      )
    case 'remote_status':
      return remoteStatus() as T
    case 'diagnostics_devices':
    case 'diagnostics_play_sweep':
    case 'diagnostics_stop_audio':
    case 'diagnostics_loopback':
    case 'diagnostics_correction':
    case 'diagnostics_app_exclusion':
    case 'diagnostics_survey_roundtrip':
    case 'diagnostics_phone_link':
    case 'diagnostics_report_path':
    case 'diagnostics_export_report':
    case 'diagnostics_report_link':
    case 'diagnostics_pending_crash':
    case 'diagnostics_dropouts':
      return mockDiagnostics<T>(command, args)
    case 'remote_enable':
      remoteOn = true
      remoteError = null
      if (args?.remember === true) setMockRemotePreference(true)
      return remoteStatus() as T
    case 'remote_disable':
      remoteOn = false
      remoteError = null
      remotePairing = null
      if (args?.remember === true) setMockRemotePreference(false)
      return remoteStatus() as T
    case 'remote_pairing_start':
      return startRemotePairing() as T
    case 'remote_devices_list':
      return { devices: remoteDeviceRows() } as T
    case 'remote_devices_revoke': {
      const id = String(args?.id ?? '')
      remoteDevices = remoteDevices.filter((device) => device.id !== id)
      return { devices: remoteDeviceRows() } as T
    }
    case 'remote_survey_start':
      return startRemoteSurvey(
        typeof args?.name === 'string' ? args.name : undefined,
        typeof args?.pointCount === 'number' ? args.pointCount : undefined,
        typeof args?.draftId === 'string' ? args.draftId : undefined,
      ) as T
    case 'remote_survey_resume':
      return resumeRemoteSurvey(String(args?.draftId ?? '')) as T
    case 'remote_survey_stop':
      return stopRemoteSurvey() as T
    case 'remote_survey_status':
      return remoteSurveyStatus() as T
    case 'remote_survey_capture':
      return (await phoneCapture(args?.request as PhoneCaptureRequest)) as T
    case 'remote_survey_capture_cancel':
      mockPhoneCaptureRun += 1
      return undefined as T
    case 'eq_library_list':
      return clone(mockEqLibrary) as T
    case 'eq_library_save': {
      const draft = args?.entry as EqLibraryDraft
      const now = Date.now()
      const existing = mockEqLibrary.find((row) => row.id === draft.id)
      mockEqId += 1
      const entry: EqLibraryEntry = {
        id: existing?.id ?? draft.id ?? `eq-mock-${mockEqId}`,
        name: draft.name.trim(),
        kind: draft.kind,
        sourceFormat: draft.sourceFormat,
        fileName: draft.fileName,
        sha256: draft.sha256,
        createdAtMs: existing?.createdAtMs ?? now,
        updatedAtMs: now,
        eq: clone(draft.eq),
      }
      mockEqLibrary = mockEqLibrary.filter((row) => row.id !== entry.id).concat(entry)
      return clone(entry) as T
    }
    case 'eq_library_rename': {
      const row = mockEqLibrary.find((candidate) => candidate.id === args?.id)
      if (!row) mockError('eq_library.not_found', `EQ \`${args?.id}\` not found`)
      row.name = String(args?.name ?? '').trim()
      row.updatedAtMs = Date.now()
      return clone(row) as T
    }
    case 'eq_library_delete': {
      mockEqLibrary = mockEqLibrary.filter((row) => row.id !== args?.id)
      return undefined as T
    }
    case 'eq_import_preview': {
      const text = String(args?.text ?? '')
      if (!/^\s*(Preamp:|Filter\s*\d+:)/im.test(text)) {
        mockError('eq.import.unrecognized', 'This does not look like an EQ file.')
      }
      const eq = parseMockApo(text)
      const preview: EqImport = {
        format: 'apo',
        formatLabel: 'Equalizer APO config',
        sha256: fakeSha256(text),
        eq,
        filterCount: eq.parametric.bands.length,
        pointCount: 0,
        maxFilters: 16,
        overBudget: eq.parametric.bands.length > 16,
        skipped: [],
        correction: null,
        correctionError: 'Only headphone files can be a correction.',
      }
      return clone(preview) as T
    }
    case 'eq_export':
      // Browser preview: every format gets the APO text.
      return exportApo(args?.eq as GlobalEq) as T
    case 'eq_export_file':
      return undefined as T
    case 'headphone_import_text': {
      const correction = parseHeadphoneCorrection(
        String(args?.text ?? ''),
        String(args?.name ?? ''),
      )
      return clone(correction) as T
    }
    default:
      throw { code: 'error', message: `unknown command: ${command}` }
  }
}

// ---------------------------------------------------------------------------
// Hardware check (browser mock). Shapes mirror diagnostics_commands.rs.
// ---------------------------------------------------------------------------

let diagnosticsVolume = 0.4

const MOCK_DEVICES = [
  {
    uid: 'mock-desk-speakers',
    name: 'Desk speakers',
    kind: 'output',
    transport: 'usb',
    inputChannels: 0,
    outputChannels: 2,
    nominalSampleRate: 48000,
    availableSampleRates: [44100, 48000, 96000],
    isDefault: true,
    alive: true,
  },
  {
    uid: 'mock-headphones',
    name: 'Headphones',
    kind: 'output',
    transport: 'bluetooth',
    inputChannels: 0,
    outputChannels: 2,
    nominalSampleRate: 48000,
    availableSampleRates: [48000],
    isDefault: false,
    alive: true,
  },
  {
    uid: 'mock-umik-1',
    name: 'UMIK-1',
    kind: 'input',
    transport: 'usb',
    inputChannels: 1,
    outputChannels: 0,
    nominalSampleRate: 48000,
    availableSampleRates: [44100, 48000, 96000],
    isDefault: true,
    alive: true,
  },
]

const MOCK_CHECK_LEVEL_MIN = -60
const MOCK_CHECK_LEVEL_MAX = -12

function mockRejectLevel(level: unknown): void {
  if (typeof level !== 'number' || level < MOCK_CHECK_LEVEL_MIN || level > MOCK_CHECK_LEVEL_MAX) {
    throw {
      code: 'diagnostics.level',
      message: `The check level must be between ${MOCK_CHECK_LEVEL_MIN} and ${MOCK_CHECK_LEVEL_MAX} dBFS.`,
    }
  }
}

function mockDiagnostics<T>(command: string, args?: Record<string, unknown>): T {
  switch (command) {
    case 'diagnostics_devices': {
      const writeTest = args?.writeTest !== false
      const before = Math.round(diagnosticsVolume * 1000) / 10
      const probe = writeTest
        ? {
            status: 'pass',
            detail: 'Stepped the volume by one point and restored it.',
            originalPercent: before,
            probePercent: before + 1,
            restoredPercent: before,
          }
        : null
      return {
        status: 'pass',
        summary: `${MOCK_DEVICES.filter((d) => d.kind === 'output').length} output and ${MOCK_DEVICES.filter((d) => d.kind === 'input').length} input devices.${probe ? ' ' + probe.detail : ''}`,
        devices: MOCK_DEVICES.map((device) => ({
          ...device,
          volume:
            device.kind === 'output'
              ? { levelPercent: before, writable: true, path: 'hardware' }
              : null,
        })),
        volumeTest: probe,
      } as T
    }
    case 'diagnostics_play_sweep': {
      const request = (args?.request ?? {}) as { levelDbfs?: number; channels?: number[] }
      mockRejectLevel(request.levelDbfs)
      return {
        completed: true,
        stopped: false,
        channels: request.channels ?? [0],
        levelDbfs: request.levelDbfs ?? -30,
        durationMs: 2250,
      } as T
    }
    case 'diagnostics_stop_audio':
      return false as T
    case 'diagnostics_loopback': {
      const request = (args?.request ?? {}) as { levelDbfs?: number }
      mockRejectLevel(request.levelDbfs)
      const left = {
        directDelayMs: 3.2,
        loopbackDelayMs: null,
        snrDb: 44,
        peakDbfs: -18.4,
        clipped: false,
        tooQuiet: false,
      }
      const right = { ...left, directDelayMs: 3.6 }
      return {
        status: 'pass',
        summary: 'Latency 3.4 ms, L/R arrival difference +0.40 ms, peak -18.4 dBFS.',
        stopped: false,
        left,
        right,
        latencyMs: 3.4,
        arrivalDifferenceMs: 0.4,
        warnings: [],
      } as T
    }
    case 'diagnostics_correction':
      return {
        status: 'pass',
        summary:
          'Correction enabled with 1 stage. Right channel aligned by 1.0 ms. Bypass crossfade settled in 10.0 ms.',
        enabled: true,
        stageCount: 1,
        bypassEngaged: true,
        bypassReleased: true,
        channelDelayMs: [0, 1],
        crossfadeCompleted: true,
        crossfadeSettleMs: 10,
        crossfadeMaxError: 0,
      } as T
    case 'diagnostics_app_exclusion': {
      const identifier = typeof args?.identifier === 'string' ? args.identifier : null
      const candidates = [
        { identifier: 'com.apple.Music', name: 'Music' },
        { identifier: 'org.videolan.vlc', name: 'VLC' },
      ]
      if (!identifier) {
        return {
          status: 'skipped',
          summary: 'Choose an app to check.',
          supported: true,
          identifier: null,
          running: false,
          processObjects: 0,
          liveTapRunning: false,
          excludedInLiveTap: false,
          candidates,
        } as T
      }
      return {
        status: 'skipped',
        summary: `${identifier} is not playing audio right now. Start audio in the app and check again.`,
        supported: true,
        identifier,
        running: false,
        processObjects: 0,
        liveTapRunning: false,
        excludedInLiveTap: false,
        candidates,
      } as T
    }
    case 'diagnostics_survey_roundtrip':
      return {
        status: 'pass',
        summary: 'A synthetic recording saved, reloaded with a matching SHA-256, and was deleted.',
        samples: 4096,
        restored: 1,
        restoreFailures: 0,
        sha256: 'mock-sha256',
        sha256Matches: true,
        deleted: true,
      } as T
    case 'diagnostics_phone_link':
      return (
        remoteOn
          ? {
              status: 'pass',
              summary: `Remote is listening on port 8443 with a pinned certificate. ${liveDeviceIds().length} phone connection(s) open right now.`,
              enabled: true,
              running: true,
              port: 8443,
              mdns: true,
              certificatePin: MOCK_REMOTE_PIN,
              pairedDevices: remoteDevices.length,
              connectedPhones: liveDeviceIds().length,
            }
          : {
              status: 'skipped',
              summary: 'Remote is off. Turn it on under Remote devices, then run this check again.',
              enabled: false,
              running: false,
              port: null,
              mdns: false,
              certificatePin: null,
              pairedDevices: remoteDevices.length,
              connectedPhones: 0,
            }
      ) as T
    case 'diagnostics_report_path':
      return { path: '~/Documents/Neutrafi-report-20261120-100000.zip' } as T
    case 'diagnostics_dropouts':
      return {
        available: true,
        launchedAt: '2026-11-20T10:00:00Z',
        counts: { overloads: 0, underruns: 0, panics: 0 },
      } as T
    case 'diagnostics_export_report': {
      const path = String(args?.path ?? '')
      if (!path) throw { code: 'report.path', message: 'Enter a report path.' }
      return {
        path: path.endsWith('.zip') ? path : `${path}.zip`,
        overall: 'incomplete',
        leftOut: [],
      } as T
    }
    case 'diagnostics_report_link':
      // The browser preview has no logs or devices to put in the form.
      return 'https://github.com/neutrafi/neutrafi/issues/new?template=bug_report.yml&component=Desktop%20app' as T
    case 'diagnostics_pending_crash':
      return null as T
    default:
      throw { code: 'error', message: `unknown command: ${command}` }
  }
}
