/**
 * Host-level facts for Settings and onboarding: app info, OS permission
 * status, OS settings links and the installed-plugin scan. The browser
 * preview's simulated values live in mock/host.ts. `isHostSimulated()` is
 * true there so the UI can say so.
 */
import { call, isTauri } from './api'

export type PermissionState =
  'authorized' | 'denied' | 'restricted' | 'notDetermined' | 'unknown' | 'unsupported'

export interface HostInfo {
  version: string
  platform: string
  license: string
  sourceUrl: string
}

export interface HostPermissions {
  microphone: PermissionState
  systemAudio: PermissionState
  platform: string
  canOpenSettings: boolean
  liveCorrection: boolean
  roomMeasurement: boolean
  /** Whether Correction off can step Neutrafi out of the audio path. */
  bitPerfect?: boolean
}

/** Shown where Correction cannot run here; the Correction switch says the same. */
export const LIVE_CORRECTION_UNAVAILABLE = 'Live correction is not available on this system.'
/** Linux asks no microphone permission, so the row says so instead of offering a prompt. */
export const NO_MIC_PROMPT_LINUX =
  'Linux does not ask for microphone access. Room measurement can use it at any time.'
/** Linux has no system audio prompt: Neutrafi becomes the output apps play to. */
export const NO_SYSTEM_AUDIO_PROMPT_LINUX =
  'Linux does not ask for system audio access. Apps play to Neutrafi, which passes the sound on to your output.'
/** Windows keeps microphone access in its Privacy settings; no prompt is shown per app. */
export const WINDOWS_MIC_PRIVACY =
  'Windows microphone access is in Settings › Privacy & security › Microphone.'
/** Shown on a platform where Correction off cannot bypass the live path. */
export const BIT_PERFECT_UNAVAILABLE = 'Bit-perfect is not available on this system.'

export type PermissionPane = 'microphone' | 'systemAudio' | 'accessibility'

type PluginFormat = 'AU' | 'VST3' | 'CLAP'

interface PluginInstall {
  format: PluginFormat
  path: string
  scope: 'user' | 'system'
}

export interface PluginStatus {
  platform: string
  installed: PluginInstall[]
  scannedPaths: string[]
}

/** True when the values come from the browser preview, not the OS. */
export const isHostSimulated = (): boolean => !isTauri

export const hostAppInfo = (): Promise<HostInfo> => call<HostInfo>('host_app_info')

export const hostPermissions = (): Promise<HostPermissions> =>
  call<HostPermissions>('host_permissions')

/** Ask the OS for microphone access (desktop: the real prompt). */
export async function hostRequestMicrophone(): Promise<PermissionState> {
  const result = await call<{ status: PermissionState }>('measure_request_permission')
  return result.status
}

/** macOS: show the Accessibility prompt for the volume keys now (onboarding). */
export async function hostRequestAccessibility(): Promise<void> {
  await call<void>('media_keys_request_trust')
}

/** `sound` opens the Windows Sound settings page. */
export async function hostOpenSystemSettings(pane: PermissionPane | 'sound'): Promise<void> {
  await call<void>('host_open_system_settings', { pane })
}

export async function hostOpenUrl(url: string): Promise<void> {
  await call<void>('host_open_url', { url })
}

export const hostPluginStatus = (): Promise<PluginStatus> =>
  call<PluginStatus>('host_plugin_status')

export function permissionLabel(state: PermissionState): string {
  switch (state) {
    case 'authorized':
      return 'Allowed'
    case 'denied':
      return 'Blocked'
    case 'restricted':
      return 'Restricted by your system'
    case 'notDetermined':
      return 'Not asked yet'
    case 'unsupported':
      return 'Not applicable on this system'
    default:
      return 'Not checked'
  }
}
