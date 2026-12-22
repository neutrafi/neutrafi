import { appsCommands } from './apps'
import { outputsCommands } from './outputs'
import { roomCommands } from './room'
import { captureCommands } from './capture'
import { hostCommands } from './host'
import { volumeCommands } from './volume'
import { phoneCommands } from './phone'
import { trayCommands } from './tray'
import { measureCommands } from './measure'
import { eqOnlineCommands } from './eqOnline'
import { editSound, forgetProfile, setCorrection, snapshotOf, soundCommands } from './sounds'
import { mockState } from './mockState'
import {
  emitMockAudio,
  emitMockCorrection,
  emitMockProfiles,
  emitMockRemoteStatus,
} from './mockEvents'
import { activeVolume } from './outputsState'
import { approximateResponse, defaultBand, defaultSettings } from '../eq'
import { targetResponseDb } from '../target'
import type { PhoneCaptureRequest } from '../api'
import { IDLE_CHECK } from '../check'
import type { UserConfig } from '../configTypes'
import type { ShortcutsState } from '../shortcutsApi'
import type {
  CheckSettings,
  EqImport,
  EqLibraryDraft,
  EqLibraryEntry,
  CorrectionSettings,
  FilterKind,
  GlobalEq,
  OutputSound,
  ParametricBand,
  Profile,
  TargetParams,
  TargetShape,
} from '../../types'
import { FILTER_TYPES } from '../../types'
import { clone, fakeSha256, parseHeadphoneCorrection, parseMockApo } from './mockParse'
import {
  phoneCapture,
  remoteDeviceRows,
  remoteStatus,
  remoteSurveyStatus,
  resumeRemoteSurvey,
  startRemotePairing,
  startRemoteSurvey,
  stopRemoteSurvey,
} from './mockRemote'
import {
  cloneConfigValue,
  loadMockConfig,
  mockConfigSnapshot,
  saveMockConfig,
  setMockRemotePreference,
} from './mockConfig'
import { findProfile, profileList, readMockProfileFile } from './mockProfiles'
import { mockError, state } from './index'
import {
  audioStatus,
  checkSnapshot,
  correctionSettingsFromProfile,
  correctionSnapshot,
  exportApo,
  validateCheck,
} from './mockCorrection'
import { mockDiagnostics } from './mockDiagnostics'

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

/** The output a command names, or null for the one that plays. */
const outputOf = (args?: Record<string, unknown>) => (args?.output as string | null) ?? null

/** The EQ of an output, as every EQ command changes it: an edit to what plays ends an audition. */
function setMockEq(
  args: Record<string, unknown> | undefined,
  patch: Partial<Pick<OutputSound, 'eq' | 'eqEntry'>>,
) {
  const output = outputOf(args) ?? mockState.playing
  if (patch.eq && output === mockState.playing) mockState.eqAudition = null
  editSound(output, patch)
  return state(output)
}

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
  eqOnlineCommands,
  soundCommands,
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
      if (mockState.mockConfigProblem) {
        throw {
          code: mockState.mockConfigProblem.code,
          message: mockState.mockConfigProblem.message,
          ...(mockState.mockConfigProblem.line === undefined
            ? {}
            : { line: mockState.mockConfigProblem.line }),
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
        case 'eq':
          next.eq = { ...next.eq, ...(value as unknown as UserConfig['eq']) }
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
          error: mockState.mockShortcutErrors[keys] ?? null,
        }))
      return { supported: true, reason: null, shortcuts } as ShortcutsState as T
    }
    case 'shortcuts_pause':
      return undefined as T
    case 'launch_at_login_status':
      return {
        value: loadMockConfig().general.launch_at_login,
        error: mockState.mockLaunchAtLoginError,
      } as T
    case 'launch_at_login_set': {
      if (mockState.mockConfigProblem) {
        throw {
          code: mockState.mockConfigProblem.code,
          message: mockState.mockConfigProblem.message,
          ...(mockState.mockConfigProblem.line === undefined
            ? {}
            : { line: mockState.mockConfigProblem.line }),
        }
      }
      const enabled = Boolean(args?.enabled)
      const next = cloneConfigValue(loadMockConfig())
      next.general = { ...next.general, launch_at_login: enabled }
      saveMockConfig(next)
      return { value: enabled, error: mockState.mockLaunchAtLoginError } as T
    }
    case 'config_open':
      return undefined as T
    case 'get_state':
      return state(outputOf(args)) as T
    case 'set_settings': {
      const next = args?.settings
      // Test hook: lets e2e assert how often the apply API is hit.
      if (typeof window !== 'undefined') {
        const w = window as unknown as { __nfSetSettingsCalls?: number }
        w.__nfSetSettingsCalls = (w.__nfSetSettingsCalls ?? 0) + 1
      }
      return (next ? setMockEq(args, { eq: next as GlobalEq }) : state(outputOf(args))) as T
    }
    case 'eq_load':
      return setMockEq(args, {
        eq: args?.settings as GlobalEq,
        eqEntry: (args?.entryId as string | null) ?? null,
      }) as T
    case 'eq_set_entry':
      return setMockEq(args, { eqEntry: (args?.entryId as string | null) ?? null }) as T
    case 'eq_audition':
      mockState.eqAudition = clone((args?.settings as GlobalEq | null) ?? null)
      return undefined as T
    case 'reset':
      return setMockEq(args, { eq: defaultSettings() }) as T
    case 'export_apo':
      return exportApo(state(outputOf(args)).settings) as T
    case 'preview_response': {
      const frequencies = (args?.frequencies as number[] | undefined) ?? []
      return frequencies.map((hz) => approximateResponse(mockState.settings, hz)) as T
    }
    case 'make_band':
      return mockMakeBand(args ?? {}) as T
    case 'audio_explained':
      // The preview has no audio that could start by itself.
      return undefined as T
    case 'audio_status':
      return audioStatus() as T
    case 'effect_setup':
      mockState.effectState = null
      return undefined as T
    case 'start_audio':
      mockState.audioRunning = true
      emitMockAudio(activeVolume())
      return audioStatus() as T
    case 'restart_audio':
      mockState.audioRunning = true
      mockState.correctionFaulted = false
      emitMockAudio(activeVolume())
      return audioStatus() as T
    case 'stop_audio':
      mockState.audioRunning = false
      // The Check override ends with the session, as on the desktop.
      mockState.checkSettings = IDLE_CHECK
      emitMockAudio(activeVolume())
      return audioStatus() as T
    case 'check_get':
      return checkSnapshot() as T
    case 'check_set':
      mockState.checkSettings = validateCheck(args?.settings as CheckSettings | undefined)
      return checkSnapshot() as T
    case 'check_clear':
      mockState.checkSettings = IDLE_CHECK
      return checkSnapshot() as T
    case 'apply_apo': {
      let eq: GlobalEq
      try {
        eq = parseMockApo(String(args?.text ?? ''))
      } catch (error) {
        mockError('eq.import.invalid', error instanceof Error ? error.message : String(error))
      }
      return setMockEq(args, { eq }) as T
    }
    case 'profile_list':
      return profileList() as T
    case 'profile_get':
      return clone(findProfile(String(args?.id ?? ''))) as T
    case 'profile_save': {
      const profile = args?.profile as Profile | undefined
      if (!profile) mockError('profile.invalid', 'missing profile document')
      const index = mockState.profiles.findIndex((candidate) => candidate.id === profile.id)
      const saved = clone(profile)
      if (index >= 0) mockState.profiles[index] = saved
      else mockState.profiles = [...mockState.profiles, saved]
      // The output that plays it hears the change.
      if (mockState.activeProfileId === saved.id) {
        mockState.correction.design = correctionSettingsFromProfile(saved)
        emitMockCorrection(correctionSnapshot())
      }
      return clone(saved) as T
    }
    case 'profile_delete': {
      const id = String(args?.id ?? '')
      findProfile(id)
      if (id === 'flat') {
        mockError(
          'profile.in_use',
          'Flat is what an output without a correction uses, so it cannot be deleted.',
        )
      }
      forgetProfile(id)
      mockState.profiles = mockState.profiles.filter((profile) => profile.id !== id)
      emitMockProfiles()
      return profileList() as T
    }
    case 'profile_activate': {
      const profile = findProfile(String(args?.id ?? ''))
      setCorrection(outputOf(args), profile)
      return clone(profile) as T
    }
    case 'profile_export': {
      const profile = findProfile(String(args?.id ?? ''))
      mockState.mockProfileFiles.set(String(args?.path ?? ''), JSON.stringify(profile, null, 2))
      return undefined as T
    }
    case 'profile_import':
      return readMockProfileFile(String(args?.path ?? '')) as T
    case 'profile_create': {
      const profile = args?.profile as Profile | undefined
      if (!profile) mockError('profile.invalid', 'missing profile document')
      const id = profile.id.toLowerCase()
      if (mockState.profiles.some((candidate) => candidate.id.toLowerCase() === id)) {
        mockError('profile.exists', `a profile with id \`${profile.id}\` already exists`)
      }
      mockState.profiles = [...mockState.profiles, clone(profile)]
      return clone(profile) as T
    }
    case 'get_correction':
      return snapshotOf(outputOf(args)) as T
    case 'correction_set_enabled':
      mockState.correction.on = Boolean(args?.enabled)
      if (!mockState.correction.on) mockState.correction.bypassed = false
      return correctionSnapshot() as T
    case 'correction_set_preview':
      mockState.correction.preview = (args?.settings as CorrectionSettings | null) ?? null
      return correctionSnapshot() as T
    case 'correction_set_bypass':
      mockState.correction.bypassed = Boolean(args?.bypassed)
      mockState.correction.keepEq = Boolean(args?.keepEq)
      return correctionSnapshot() as T
    case 'correction_set_compare_offset': {
      const raw = args?.offsetDb
      mockState.correction.compareOffsetDb = typeof raw === 'number' ? raw : 0
      return correctionSnapshot() as T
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
      mockState.remoteOn = true
      mockState.remoteError = null
      if (args?.remember === true) setMockRemotePreference(true)
      emitMockRemoteStatus()
      return remoteStatus() as T
    case 'remote_disable':
      mockState.remoteOn = false
      mockState.remoteError = null
      mockState.remotePairing = null
      if (args?.remember === true) setMockRemotePreference(false)
      emitMockRemoteStatus()
      return remoteStatus() as T
    case 'remote_pairing_start': {
      const pairing = startRemotePairing() as T
      emitMockRemoteStatus()
      return pairing
    }
    case 'remote_devices_list':
      return { devices: remoteDeviceRows() } as T
    case 'remote_devices_revoke': {
      const id = String(args?.id ?? '')
      mockState.remoteDevices = mockState.remoteDevices.filter((device) => device.id !== id)
      emitMockRemoteStatus()
      return { devices: remoteDeviceRows() } as T
    }
    case 'remote_survey_start': {
      const status = startRemoteSurvey(
        typeof args?.name === 'string' ? args.name : undefined,
        typeof args?.pointCount === 'number' ? args.pointCount : undefined,
        typeof args?.draftId === 'string' ? args.draftId : undefined,
      ) as T
      emitMockRemoteStatus()
      return status
    }
    case 'remote_survey_resume': {
      const resumed = resumeRemoteSurvey(String(args?.draftId ?? '')) as T
      emitMockRemoteStatus()
      return resumed
    }
    case 'remote_survey_stop': {
      const stopped = stopRemoteSurvey() as T
      emitMockRemoteStatus()
      return stopped
    }
    case 'remote_survey_status':
      return remoteSurveyStatus() as T
    case 'remote_survey_capture':
      return (await phoneCapture(args?.request as PhoneCaptureRequest)) as T
    case 'remote_survey_capture_cancel':
      mockState.mockPhoneCaptureRun += 1
      return undefined as T
    case 'eq_library_list':
      return clone(mockState.mockEqLibrary) as T
    case 'eq_library_save': {
      const draft = args?.entry as EqLibraryDraft
      const now = Date.now()
      const existing = mockState.mockEqLibrary.find((row) => row.id === draft.id)
      mockState.mockEqId += 1
      const entry: EqLibraryEntry = {
        id: existing?.id ?? draft.id ?? `eq-mock-${mockState.mockEqId}`,
        name: draft.name.trim(),
        kind: draft.kind,
        sourceFormat: draft.sourceFormat,
        fileName: draft.fileName,
        sha256: draft.sha256,
        createdAtMs: existing?.createdAtMs ?? now,
        updatedAtMs: now,
        eq: clone(draft.eq),
      }
      mockState.mockEqLibrary = mockState.mockEqLibrary
        .filter((row) => row.id !== entry.id)
        .concat(entry)
      return clone(entry) as T
    }
    case 'eq_library_rename': {
      const row = mockState.mockEqLibrary.find((candidate) => candidate.id === args?.id)
      if (!row) mockError('eq_library.not_found', `EQ \`${args?.id}\` not found`)
      row.name = String(args?.name ?? '').trim()
      row.updatedAtMs = Date.now()
      return clone(row) as T
    }
    case 'eq_library_delete': {
      mockState.mockEqLibrary = mockState.mockEqLibrary.filter((row) => row.id !== args?.id)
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
    case 'target_export_file':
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
