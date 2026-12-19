import { call, subscribe } from './api'
import { RUNNING_APPS } from './mock/apps'
import type { Platform } from './platform'

export { resetAppsMock } from './mock/apps'

type AppStatus = 'active' | 'waiting' | 'excluded' | 'no-tap'
type AppsPermission = 'granted' | 'denied'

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
  /** Bit-perfect when Correction is off: Neutrafi is out of the audio path. Absent in older mocks. */
  steppedAside?: boolean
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

export interface AppActivity {
  identifier: string
  /** 0–100 peak activity; not a calibrated level. */
  activity: number
}

/** Live activity peaks; apps the host cannot meter are left out. */
export const getAppsActivity = (): Promise<AppActivity[]> => call<AppActivity[]>('apps_activity')

export const getAppsState = (): Promise<AppsState> => call<AppsState>('apps_state')

/**
 * Push the persisted exclusion list into the live engine at launch, before the
 * Apps page has been opened. Older hosts without the command are a no-op.
 */
export async function syncExclusions(): Promise<void> {
  try {
    await call<void>('apps_sync_exclusions')
  } catch {
    // The Apps page still syncs on load; a missing command is not fatal.
  }
}

/** Reload when app state changes outside the Apps page. */
export async function subscribeAppsChanges(onChange: () => void): Promise<() => void> {
  try {
    return await subscribe('apps://changed', () => onChange())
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
  return call<AppsState>('apps_set_level', { identifier: id, level })
}

export async function setAppMuted(id: string, muted: boolean): Promise<AppsState> {
  return call<AppsState>('apps_set_muted', { identifier: id, muted })
}

export async function setDuckingEnabled(enabled: boolean): Promise<AppsState> {
  return call<AppsState>('apps_set_ducking', { enabled })
}

export async function setDuckLevel(level: number): Promise<AppsState> {
  return call<AppsState>('apps_set_duck_level', { level })
}

/** The browser mock also reads `initial` and `color` for a new row; the desktop ignores them. */
export async function addApp(input: AddAppInput): Promise<AppsState> {
  return call<AppsState>('apps_add', {
    identifier: input.identifier,
    name: input.name ?? null,
    initial: input.initial,
    color: input.color,
  })
}

export async function removeApp(id: string): Promise<AppsState> {
  return call<AppsState>('apps_remove', { identifier: id })
}

export async function pinApp(id: string, name?: string): Promise<AppsState> {
  return call<AppsState>('apps_pin', { identifier: id, name: name ?? null })
}

export async function unpinApp(id: string): Promise<AppsState> {
  return call<AppsState>('apps_unpin', { identifier: id })
}

export async function hideApp(id: string): Promise<AppsState> {
  return call<AppsState>('apps_hide', { identifier: id })
}

export async function unhideApp(id: string): Promise<AppsState> {
  return call<AppsState>('apps_unhide', { identifier: id })
}

export async function addExclusion(identifier: string, name?: string): Promise<AppsState> {
  return call<AppsState>('apps_add_exclusion', { identifier, name: name ?? null })
}

export async function removeExclusion(id: string): Promise<AppsState> {
  return call<AppsState>('apps_remove_exclusion', { id })
}
