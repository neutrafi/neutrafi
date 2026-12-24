import { MOCK_OUTPUT_ID, mockState } from './mockState'
import { resolvePlatform } from '../platform'
import { defaultSettings, usesGain } from '../eq'
import { DEFAULT_PROFILE_ID, seedProfiles, targetValues } from '../profiles'
import { IDLE_CHECK, MAX_CHECK_OFFSET_DB, MIN_CHECK_OFFSET_DB, TRANSLATION_DEVICES } from '../check'
import type {
  AudioStatus,
  CheckSettings,
  CheckSnapshot,
  CorrectionSettings,
  CorrectionSnapshot,
  GlobalEq,
  Profile,
} from '../../types'
import { FILTER_TYPES, GRAPHIC_FREQUENCIES } from '../../types'
import { mockError } from './index'
import { resetMockEvents } from './mockEvents'
import { clone, parseMockApo } from './mockParse'
import { MOCK_CONFIG_KEY, seedRemoteDevices } from './mockFixtures'

/** As the desktop's EQ engine: a filter or a preamp to apply. */
function eqActive(eq: GlobalEq): boolean {
  const graphic = eq.graphic.enabled && eq.graphic.bandsDb.some((gain) => gain !== 0)
  const parametric =
    eq.parametric.enabled &&
    eq.parametric.bands.some((band) => band.enabled && (!usesGain(band.kind) || band.gainDb !== 0))
  return eq.enabled && (graphic || parametric || eq.preampDb !== 0)
}

/** Mirrors CorrectionControl::plays: the words for what is in the sound now. */
function plays(
  corrects: boolean,
  source: CorrectionSettings['source'],
  profileId: string | null,
  { eqHeard, eqActive, targetActive }: Record<'eqHeard' | 'eqActive' | 'targetActive', boolean>,
): string {
  if (corrects && source !== 'none') {
    const saved = mockState.profiles.find((profile) => profile.id === profileId)
    return saved?.name ?? (source === 'room' ? 'Room correction' : 'Headphone correction')
  }
  if (eqHeard && eqActive) return targetActive ? 'EQ and Target' : 'EQ only'
  if (eqHeard && targetActive) return 'Target only'
  return corrects ? 'Nothing to change' : 'Original sound'
}

/** The snapshot the desktop would report for the mock's correction state. */
export function correctionSnapshot(
  state = mockState.correction,
  eq = mockState.eqAudition ?? mockState.settings,
  output = mockState.playing,
  target = mockState.target,
  profileId = mockState.activeProfileId,
): CorrectionSnapshot {
  const { on, design, preview, bypassed, keepEq, compareOffsetDb } = state
  const settings = { ...clone(preview ?? design), enabled: on }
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
  // Mirrors CorrectionSnapshot::headroom_db with safety.autoGain on: the
  // correction preamp, plus the cut that covers the largest boost while the
  // correction plays. Zero when Neutrafi is off. The preview leaves out the EQ.
  const preampDb = Math.min(settings.preampDb, 0)
  const headroomDb = on ? preampDb - (bypassed ? 0 : Math.max(0, peakGainDb)) : 0
  const heard = {
    eqHeard: on && (!bypassed || keepEq),
    eqActive: eqActive(eq),
    targetActive: settings.source !== 'room' && Object.values(targetValues(target)).some(Boolean),
  }
  return {
    settings,
    bypassed,
    ...heard,
    compareOffsetDb,
    headroomDb,
    preampDb,
    peakGainDb,
    peakFrequencyHz,
    stageCount,
    sampleRate: 48000,
    // The browser mock does not model the Align arrival times delay.
    channelDelayMs: [0, 0],
    output,
    plays: plays(on && !bypassed, settings.source, preview ? null : profileId, heard),
    correctionError: null,
  }
}

export function correctionSettingsFromProfile(profile: Profile | null): CorrectionSettings {
  if (!profile || profile.correction.mode === 'none') {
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
export function initialCorrection(): typeof mockState.correction {
  const active = mockState.profiles.find((profile) => profile.id === mockState.activeProfileId)
  return {
    on: true,
    design: correctionSettingsFromProfile(active ?? null),
    preview: null,
    bypassed: false,
    keepEq: false,
    compareOffsetDb: 0,
  }
}

/** Reset all in-memory backend state (used by Vitest between cases). */
export function resetMockBackend(): void {
  resetMockEvents()
  mockState.playing = MOCK_OUTPUT_ID
  mockState.playingName = ''
  mockState.target = { preset: 'flat' }
  mockState.otherSounds = {}
  mockState.settings = defaultSettings()
  mockState.eqEntryId = null
  mockState.eqAudition = null
  mockState.audioRunning = false
  mockState.effectState = null
  mockState.correctionFaulted = false
  mockState.profiles = seedProfiles()
  mockState.activeProfileId = DEFAULT_PROFILE_ID
  mockState.correction = initialCorrection()
  mockState.checkSettings = IDLE_CHECK
  mockState.remoteOn = false
  mockState.remoteError = null
  mockState.remotePairing = null
  mockState.remoteQuestion = null
  mockState.remoteDevices = seedRemoteDevices()
  mockState.remoteSurvey = null
  mockState.diagnosticsVolume = 0.4
  mockState.mockSavedDraftId = null
  mockState.mockLinkExpired = false
  mockState.mockPhoneCaptureRun = 0
  mockState.mockProfileFiles = new Map()
  mockState.mockProfileVersions = new Map()
  mockState.mockRoomSources = new Map()
  mockState.mockEqLibrary = []
  mockState.mockEqId = 0
  mockState.mockConfig = null
  mockState.mockConfigProblem = null
  mockState.mockShortcutErrors = {}
  mockState.mockLaunchAtLoginError = null
  try {
    window.localStorage.removeItem(MOCK_CONFIG_KEY)
  } catch {
    // Storage unavailable.
  }
}

export function exportApo(value: GlobalEq): string {
  const lines: string[] = []
  if (Math.abs(value.preampDb) > 0.0001) lines.push(`Preamp: ${value.preampDb.toFixed(1)} dB`)
  if (value.graphic.bandsDb.some(Boolean)) lines.push('# Graphic bands')
  value.graphic.bandsDb.forEach((gain, index) => {
    if (gain) {
      lines.push(`Filter: ON PK Fc ${GRAPHIC_FREQUENCIES[index]} Hz Gain ${gain.toFixed(1)} dB Q 1`)
    }
  })
  if (value.parametric.bands.length > 0) lines.push('# Parametric bands')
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
  mockState.correctionFaulted = faulted
}

export function audioStatus(): AudioStatus {
  if (resolvePlatform() === 'win') {
    const query = typeof window === 'undefined' ? null : new URLSearchParams(window.location.search)
    const effectState =
      mockState.effectState ??
      query?.get('mockEffect') ??
      (mockState.audioRunning ? 'live' : 'ready')
    const outputName = 'Speakers'
    const setupOutputId = '{0.0.0.00000000}.{aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa}'
    switch (effectState) {
      case 'not_set_up':
      case 'not_installed':
        return {
          running: false,
          sampleRate: 0,
          bufferFrames: 0,
          message: `Neutrafi is not set up on ${outputName}.`,
          // As the desktop after its own start at launch failed.
          startError: `Neutrafi is not set up on ${outputName}.`,
          correctionFaulted: false,
          effectState,
          setupOutputId,
          setupOutputName: outputName,
        }
      case 'live':
        return {
          running: true,
          sampleRate: 48000,
          bufferFrames: 512,
          message: 'System audio is routed through Neutrafi.',
          correctionFaulted: false,
          effectState: 'live',
        }
      case 'refused':
        return {
          running: true,
          sampleRate: 48000,
          bufferFrames: 0,
          message:
            'Windows refused the Neutrafi settings (bad_json). Restart Neutrafi to try again.',
          correctionFaulted: true,
          effectState: 'refused',
        }
      case 'fault':
        return {
          running: true,
          sampleRate: 48000,
          bufferFrames: 0,
          message: 'Neutrafi stopped after an internal error. Restart Neutrafi to try again.',
          correctionFaulted: true,
          effectState: 'fault',
        }
      case 'not_loaded':
        return {
          running: true,
          sampleRate: 48000,
          bufferFrames: 0,
          message: 'Windows has not loaded the effect on this output.',
          correctionFaulted: true,
          effectState: 'not_loaded',
        }
      case 'unsupported_format':
        return {
          running: false,
          sampleRate: 48000,
          bufferFrames: 0,
          message:
            'This output plays 1 channel at 48 kHz. Neutrafi needs 2 to 8 channels and at most 384 kHz, so sound passes through unchanged.',
          correctionFaulted: false,
          effectState: 'unsupported_format',
        }
      default:
        return {
          running: true,
          sampleRate: 48000,
          bufferFrames: 0,
          message: 'Ready. Neutrafi starts with the next sound.',
          correctionFaulted: false,
          effectState: 'ready',
        }
    }
  }
  return mockState.audioRunning
    ? {
        running: true,
        sampleRate: 48000,
        bufferFrames: 256,
        message: 'Preview audio session active.',
        correctionFaulted: mockState.correctionFaulted,
      }
    : {
        running: false,
        sampleRate: 0,
        bufferFrames: 0,
        message: 'Preview only — mock audio session.',
      }
}

/** The preview plays no audio, so it reports no level match. */
export function checkSnapshot(): CheckSnapshot {
  const settings = clone(mockState.checkSettings)
  return {
    settings,
    active: settings.mix !== 'stereo' || settings.offsetDb !== 0 || settings.device !== null,
    live: mockState.audioRunning,
    matchDb: 0,
  }
}

/** Mirrors the checks in check_commands.rs `compile`. */
export function validateCheck(settings: CheckSettings | undefined): CheckSettings {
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
