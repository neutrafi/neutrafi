import { isTauri, invokeReal } from './api'
import { exclusionsNote, resolvePlatform, supportsExclusions, type Platform } from './platform'

/**
 * Browser mock for S-APPS-LIST / S-APPS-ADD / S-APPS-EXCLUSIONS.
 *
 * The desktop host has no app-level commands yet, so `appsApi` keeps the
 * contract here and the Tauri side stays behind the same functions. Scenario
 * knobs for the preview: `?apps=empty|loading|error|permission` (and
 * `?platform=mac|win|linux`).
 */
export type AppsScenario = 'default' | 'empty' | 'loading' | 'error' | 'permission'
export type AppStatus = 'active' | 'waiting' | 'excluded' | 'no-tap'
export type AppsPermission = 'granted' | 'denied'

export interface AppLevel {
  id: string
  name: string
  identifier: string
  initial: string
  color: string
  /** Saved level as a percentage (100 = unchanged, up to maxLevel for a boost). */
  level: number
  muted: boolean
  status: AppStatus
  /** 0–100 activity for the row meter; not a calibrated level. */
  activity: number
  playing: boolean
  pinned: boolean
  changed: boolean
}

export interface Exclusion {
  id: string
  name: string
  identifier: string
  /** Whether the live tap currently omits this app. */
  status?: ExclusionStatus
}

/** Per-app exclusion state reported by the host. */
export type ExclusionStatus = 'applied' | 'not-running' | 'unsupported'

export interface RunningApp {
  name: string
  identifier: string
  initial: string
  color: string
}

export interface AppsCapabilities {
  /** Per-app gain is only true when the live engine can apply it. */
  perAppVolume: boolean
  perAppMute: boolean
  listProcesses: boolean
  exclusions: boolean
  /** False when the list is saved but the tap pipeline cannot bypass apps yet. */
  exclusionsApplied: boolean
  ducking: boolean
  activityMeter: boolean
  systemMixer: boolean
  maxLevel: number
  detail?: string | null
}

export interface AppsState {
  platform: Platform
  permission: AppsPermission
  processingEnabled: boolean
  duckingEnabled: boolean
  duckLevel: number
  apps: AppLevel[]
  hiddenApps: AppLevel[]
  exclusions: Exclusion[]
  /** Processes currently producing audio. Absent in older mocks. */
  runningApps?: RunningApp[]
  capabilities?: AppsCapabilities
}

export interface AddAppInput {
  identifier: string
  name?: string
  initial?: string
  color?: string
}

export class AppsApiError extends Error {
  readonly code: string

  constructor(code: string, message: string) {
    super(message)
    this.name = 'AppsApiError'
    this.code = code
  }
}

function hasControl(value: string): boolean {
  for (const character of value) {
    const code = character.codePointAt(0) ?? 0
    if (code <= 0x1f || (code >= 0x7f && code <= 0x9f)) return true
  }
  return false
}

const APP_COLORS = ['#2F4A63', '#24453A', '#4A2733', '#2B3D52', '#4A3826', '#3C3A55', '#55402A']

const APP_IDS: Record<Platform, Record<string, string>> = {
  mac: {
    Chrome: 'com.google.Chrome',
    Spotify: 'com.spotify.client',
    Zoom: 'us.zoom.xos',
    Slack: 'com.tinyspeck.slackmacgap',
  },
  win: {
    Chrome: 'chrome.exe',
    Spotify: 'Spotify.exe',
    Zoom: 'Zoom.exe',
    Slack: 'slack.exe',
  },
  linux: {
    Chrome: 'google-chrome.desktop',
    Spotify: 'spotify.desktop',
    Zoom: 'zoom.desktop',
    Slack: 'slack.desktop',
  },
}

const RUNNING_APPS: Record<Platform, RunningApp[]> = {
  mac: [
    { name: 'Safari', identifier: 'com.apple.Safari', initial: 'S', color: '#2F4A63' },
    { name: 'Slack', identifier: 'com.tinyspeck.slackmacgap', initial: 'S', color: '#4A2733' },
    { name: 'Spotify', identifier: 'com.spotify.client', initial: 'S', color: '#24453A' },
    { name: 'Ableton Live', identifier: 'com.ableton.live', initial: 'A', color: '#3C3A55' },
    { name: 'Zoom', identifier: 'us.zoom.xos', initial: 'Z', color: '#2B3D52' },
    { name: 'Chrome', identifier: 'com.google.Chrome', initial: 'C', color: '#4A3826' },
  ],
  win: [
    { name: 'Edge', identifier: 'msedge.exe', initial: 'E', color: '#2F4A63' },
    { name: 'Slack', identifier: 'slack.exe', initial: 'S', color: '#4A2733' },
    { name: 'Spotify', identifier: 'Spotify.exe', initial: 'S', color: '#24453A' },
    { name: 'Zoom', identifier: 'Zoom.exe', initial: 'Z', color: '#2B3D52' },
    { name: 'Chrome', identifier: 'chrome.exe', initial: 'C', color: '#4A3826' },
  ],
  linux: [
    { name: 'Firefox', identifier: 'firefox.desktop', initial: 'F', color: '#2F4A63' },
    { name: 'Slack', identifier: 'slack.desktop', initial: 'S', color: '#4A2733' },
    { name: 'Spotify', identifier: 'spotify.desktop', initial: 'S', color: '#24453A' },
    { name: 'Zoom', identifier: 'zoom.desktop', initial: 'Z', color: '#2B3D52' },
    { name: 'Chrome', identifier: 'google-chrome.desktop', initial: 'C', color: '#4A3826' },
  ],
}

const DEFAULT_EXCLUSIONS: Record<Platform, Exclusion[]> = {
  mac: [
    {
      id: 'ex-logic',
      name: 'Logic Pro',
      identifier: 'com.apple.logic10',
      status: 'not-running',
    },
    {
      id: 'ex-ableton',
      name: 'Ableton Live',
      identifier: 'com.ableton.live',
      status: 'applied',
    },
    {
      id: 'ex-reaper',
      name: 'REAPER',
      identifier: 'com.cockos.reaper',
      status: 'not-running',
    },
  ],
  win: [],
  linux: [],
}

/** The mock has no live tap, so it models status from the fake process list. */
function mockExclusionStatus(platform: Platform, identifier: string): ExclusionStatus {
  const running = RUNNING_APPS[platform].some(
    (entry) => entry.identifier.toLowerCase() === identifier.toLowerCase(),
  )
  return running ? 'applied' : 'not-running'
}

let store: AppsState | null = null
let storeScenario: AppsScenario = 'default'
let firstLoadFailed = false

export function appsScenario(search?: string): AppsScenario {
  const query = search ?? (typeof window === 'undefined' ? '' : window.location.search)
  const value = new URLSearchParams(query).get('apps')
  switch (value) {
    case 'empty':
    case 'loading':
    case 'error':
    case 'permission':
      return value
    default:
      return 'default'
  }
}

function clone<T>(value: T): T {
  return structuredClone(value)
}

function seedApps(platform: Platform, scenario: AppsScenario): AppsState {
  if (scenario === 'empty') {
    return {
      platform,
      permission: 'granted',
      processingEnabled: true,
      duckingEnabled: true,
      duckLevel: 35,
      apps: [],
      hiddenApps: [],
      exclusions: [],
      runningApps: [],
      capabilities: mockCapabilities(platform),
    }
  }

  const ids = APP_IDS[platform]
  const apps: AppLevel[] = [
    {
      id: ids.Chrome,
      name: 'Chrome',
      identifier: ids.Chrome,
      initial: 'C',
      color: '#2F4A63',
      level: 80,
      muted: false,
      status: 'active',
      activity: 72,
      playing: true,
      pinned: false,
      changed: true,
    },
    {
      id: ids.Spotify,
      name: 'Spotify',
      identifier: ids.Spotify,
      initial: 'S',
      color: '#24453A',
      level: 55,
      muted: false,
      status: 'waiting',
      activity: 0,
      playing: false,
      pinned: false,
      changed: true,
    },
    {
      id: ids.Zoom,
      name: 'Zoom',
      identifier: ids.Zoom,
      initial: 'Z',
      color: '#2B3D52',
      level: 65,
      muted: false,
      status: 'active',
      activity: 44,
      playing: true,
      pinned: false,
      changed: true,
    },
    {
      id: ids.Slack,
      name: 'Slack',
      identifier: ids.Slack,
      initial: 'S',
      color: '#4A2733',
      level: 40,
      muted: false,
      status: 'waiting',
      activity: 0,
      playing: false,
      pinned: false,
      changed: true,
    },
  ]

  apps.sort((left, right) => left.name.toLowerCase().localeCompare(right.name.toLowerCase()))
  return {
    platform,
    permission: scenario === 'permission' ? 'denied' : 'granted',
    processingEnabled: true,
    duckingEnabled: true,
    duckLevel: 35,
    apps,
    hiddenApps: [],
    exclusions: DEFAULT_EXCLUSIONS[platform].map((entry) => ({ ...entry })),
    runningApps: RUNNING_APPS[platform].map((entry) => ({ ...entry })),
    capabilities: mockCapabilities(platform),
  }
}

/** Browser preview keeps every designed control live. */
function mockCapabilities(platform: Platform): AppsCapabilities {
  return {
    perAppVolume: true,
    perAppMute: true,
    listProcesses: true,
    exclusions: true,
    exclusionsApplied: true,
    ducking: true,
    activityMeter: true,
    systemMixer: platform !== 'mac',
    maxLevel: platform === 'mac' ? 200 : platform === 'linux' ? 150 : 100,
    detail: null,
  }
}

export function resetAppsMock(
  platform: Platform = resolvePlatform(),
  scenario: AppsScenario = appsScenario(),
): void {
  store = seedApps(platform, scenario)
  storeScenario = scenario
  firstLoadFailed = false
}

function ensureStore(): AppsState {
  if (!store) resetAppsMock()
  return store as AppsState
}

function assertIdentifier(identifier: string): string {
  const length = [...identifier].length
  if (length < 1 || length > 256 || identifier !== identifier.trim() || hasControl(identifier)) {
    throw new AppsApiError(
      'apps.invalid_identifier',
      'Use an app identifier: 1 to 256 characters, no control characters or leading or trailing space.',
    )
  }
  return identifier
}

function nameFromIdentifier(identifier: string): string {
  const stem = identifier.replace(/\.(exe|desktop)$/i, '')
  const last = stem.split('.').filter(Boolean).pop() ?? identifier
  return last.charAt(0).toUpperCase() + last.slice(1)
}

function newId(prefix: string): string {
  return `${prefix}-${Math.random().toString(36).slice(2, 9)}`
}

export interface AppActivity {
  identifier: string
  /** 0–100 peak activity; not a calibrated level. */
  activity: number
}

/** Live activity peaks; apps the host cannot meter are left out. */
export async function getAppsActivity(): Promise<AppActivity[]> {
  if (isTauri) return invokeReal<AppActivity[]>('apps_activity')
  return ensureStore().apps.map((app) => ({
    identifier: app.identifier.toLowerCase(),
    activity: app.status === 'waiting' ? 0 : app.activity,
  }))
}

export async function getAppsState(): Promise<AppsState> {
  if (isTauri) return invokeReal<AppsState>('apps_state')
  if (!store) resetAppsMock()
  if (storeScenario === 'loading') return new Promise<AppsState>(() => {})
  if (storeScenario === 'error' && !firstLoadFailed) {
    firstLoadFailed = true
    throw new AppsApiError(
      'apps.scan_failed',
      'Couldn’t list running apps. The audio process list is unavailable.',
    )
  }
  return clone(ensureStore())
}

/**
 * Push the persisted exclusion list into the live engine at launch, before the
 * Apps page has been opened. Older hosts without the command are a no-op.
 */
export async function syncExclusions(): Promise<void> {
  if (!isTauri) return
  try {
    await invokeReal<void>('apps_sync_exclusions')
  } catch {
    // The Apps page still syncs on load; a missing command is not fatal.
  }
}

/** Reload when app state changes outside the Apps page. */
export async function subscribeAppsChanges(onChange: () => void): Promise<() => void> {
  if (!isTauri) return () => {}
  try {
    const { listen } = await import('@tauri-apps/api/event')
    return await listen('apps://changed', () => onChange())
  } catch {
    return () => {}
  }
}

export function runningAppCandidates(platform: Platform): RunningApp[] {
  return RUNNING_APPS[platform].map((entry) => ({ ...entry }))
}

/** Running-process candidates for the add dialog, host-aware. */
export function runningAppsFor(state: AppsState): RunningApp[] {
  return state.runningApps ?? runningAppCandidates(state.platform)
}

export async function setAppLevel(id: string, level: number): Promise<AppsState> {
  if (isTauri) return invokeReal<AppsState>('apps_set_level', { identifier: id, level })
  const current = ensureStore()
  const app = current.apps.find((entry) => entry.id === id)
  if (!app) throw new AppsApiError('apps.not_found', 'That app is no longer in the list.')
  if (app.status === 'excluded') {
    throw new AppsApiError('apps.excluded', 'Excluded apps bypass gain and DSP.')
  }
  const max = current.capabilities?.maxLevel ?? 100
  app.level = Math.round(Math.max(0, Math.min(max, level)))
  app.changed = true
  return clone(current)
}

export async function setAppMuted(id: string, muted: boolean): Promise<AppsState> {
  if (isTauri) return invokeReal<AppsState>('apps_set_muted', { identifier: id, muted })
  const current = ensureStore()
  const app = current.apps.find((entry) => entry.id === id)
  if (!app) throw new AppsApiError('apps.not_found', 'That app is no longer in the list.')
  if (app.status === 'excluded') {
    throw new AppsApiError('apps.excluded', 'Apps excluded from Correction bypass mute and gain.')
  }
  app.muted = muted
  app.changed = true
  return clone(current)
}

export async function setDuckingEnabled(enabled: boolean): Promise<AppsState> {
  if (isTauri) return invokeReal<AppsState>('apps_set_ducking', { enabled })
  const current = ensureStore()
  current.duckingEnabled = enabled
  return clone(current)
}

export async function setDuckLevel(level: number): Promise<AppsState> {
  if (isTauri) return invokeReal<AppsState>('apps_set_duck_level', { level })
  const current = ensureStore()
  current.duckLevel = Math.round(Math.max(0, Math.min(100, level)))
  return clone(current)
}

export async function addApp(input: AddAppInput): Promise<AppsState> {
  if (isTauri) {
    return invokeReal<AppsState>('apps_add', {
      identifier: input.identifier,
      name: input.name ?? null,
    })
  }
  const current = ensureStore()
  if (current.permission === 'denied') {
    throw new AppsApiError(
      'apps.permission_denied',
      'System Audio Recording is off. Turn it on in Settings › Permissions first.',
    )
  }
  const identifier = assertIdentifier(input.identifier)
  const key = identifier.toLowerCase()
  const existing = current.apps.find((entry) => entry.identifier.toLowerCase() === key)
  if (existing?.pinned) {
    throw new AppsApiError('apps.duplicate', 'Already added.')
  }
  if (existing) {
    existing.pinned = true
    if (input.name?.trim()) existing.name = input.name.trim()
    return clone(current)
  }
  const hiddenIndex = current.hiddenApps.findIndex(
    (entry) => entry.identifier.toLowerCase() === key,
  )
  const hiddenApp = hiddenIndex >= 0 ? current.hiddenApps.splice(hiddenIndex, 1)[0] : null
  const name = input.name?.trim() || hiddenApp?.name || nameFromIdentifier(identifier)
  const entry: AppLevel = hiddenApp
    ? { ...hiddenApp, name, pinned: true }
    : {
        id: identifier,
        name,
        identifier,
        initial: (input.initial ?? name.charAt(0)).toUpperCase(),
        color: input.color ?? APP_COLORS[current.apps.length % APP_COLORS.length],
        level: 100,
        muted: false,
        status: 'waiting',
        activity: 0,
        playing: false,
        pinned: true,
        changed: false,
      }
  current.apps = [...current.apps.filter((app) => app.identifier !== identifier), entry]
  return clone(current)
}

export async function removeApp(id: string): Promise<AppsState> {
  if (isTauri) return invokeReal<AppsState>('apps_remove', { identifier: id })
  const current = ensureStore()
  const app = current.apps.find((entry) => entry.id === id)
  if (!app) return clone(current)
  app.level = 100
  app.muted = false
  app.changed = false
  if (!app.playing && !app.pinned) {
    current.apps = current.apps.filter((entry) => entry.id !== id)
  } else if (!app.playing) {
    app.status = 'waiting'
  }
  return clone(current)
}

export async function pinApp(id: string, name?: string): Promise<AppsState> {
  if (isTauri) return invokeReal<AppsState>('apps_pin', { identifier: id, name: name ?? null })
  const current = ensureStore()
  const key = id.toLowerCase()
  const hiddenIndex = current.hiddenApps.findIndex(
    (entry) => entry.identifier.toLowerCase() === key,
  )
  if (hiddenIndex >= 0) {
    const [entry] = current.hiddenApps.splice(hiddenIndex, 1)
    entry.pinned = true
    if (name?.trim()) entry.name = name.trim()
    current.apps.push(entry)
    return clone(current)
  }
  const app = current.apps.find((entry) => entry.id === id)
  if (!app) throw new AppsApiError('apps.not_found', 'That app is no longer in the list.')
  app.pinned = true
  if (name?.trim()) app.name = name.trim()
  return clone(current)
}

export async function unpinApp(id: string): Promise<AppsState> {
  if (isTauri) return invokeReal<AppsState>('apps_unpin', { identifier: id })
  const current = ensureStore()
  const app = current.apps.find((entry) => entry.id === id)
  if (!app) return clone(current)
  app.pinned = false
  if (!app.playing && !app.changed) {
    current.apps = current.apps.filter((entry) => entry.id !== id)
  }
  return clone(current)
}

export async function hideApp(id: string): Promise<AppsState> {
  if (isTauri) return invokeReal<AppsState>('apps_hide', { identifier: id })
  const current = ensureStore()
  const index = current.apps.findIndex((entry) => entry.id === id)
  if (index < 0) return clone(current)
  const [app] = current.apps.splice(index, 1)
  app.pinned = false
  if (!current.hiddenApps.some((entry) => entry.id === id)) {
    current.hiddenApps.push({ ...app, pinned: false })
  }
  return clone(current)
}

export async function unhideApp(id: string): Promise<AppsState> {
  if (isTauri) return invokeReal<AppsState>('apps_unhide', { identifier: id })
  const current = ensureStore()
  const index = current.hiddenApps.findIndex((entry) => entry.id === id)
  if (index < 0) return clone(current)
  const [app] = current.hiddenApps.splice(index, 1)
  app.pinned = false
  if (app.playing || app.changed) current.apps.push(app)
  return clone(current)
}

export async function addExclusion(identifier: string, name?: string): Promise<AppsState> {
  if (isTauri) {
    return invokeReal<AppsState>('apps_add_exclusion', {
      identifier,
      name: name ?? null,
    })
  }
  const current = ensureStore()
  if (!supportsExclusions(current.platform)) {
    throw new AppsApiError(
      'apps.exclusions_unsupported',
      exclusionsNote(current.platform) ?? 'Exclusions are not supported on this platform.',
    )
  }
  const value = assertIdentifier(identifier)
  if (current.exclusions.some((entry) => entry.identifier.toLowerCase() === value.toLowerCase())) {
    return clone(current)
  }
  current.exclusions.push({
    id: newId('ex'),
    name: name?.trim() || nameFromIdentifier(value),
    identifier: value,
    status: mockExclusionStatus(current.platform, value),
  })
  return clone(current)
}

export async function removeExclusion(id: string): Promise<AppsState> {
  if (isTauri) return invokeReal<AppsState>('apps_remove_exclusion', { id })
  const current = ensureStore()
  current.exclusions = current.exclusions.filter((entry) => entry.id !== id)
  return clone(current)
}
