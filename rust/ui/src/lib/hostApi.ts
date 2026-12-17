import pkg from '../../package.json'
import { invokeReal, isTauri } from './api'
import { resolvePlatform } from './platform'

/**
 * Host-level facts for Settings and onboarding: app info, OS permission
 * status, OS settings links and the installed-plugin scan.
 *
 * Every function talks to a real Tauri command in the desktop app. In a plain
 * browser (`npm run dev`, Playwright) the values are SIMULATED, and
 * `isHostSimulated()` is true so the UI can say so. Preview knobs (query
 * string, read on every call):
 *   ?mockPlugin=vst3,clap,au   pretend those formats are installed
 *   ?mockMic=authorized|denied|restricted|notDetermined   (default notDetermined)
 */

// TODO(owner): confirm the public source URL (AGPL §13)
export const SOURCE_URL = 'https://github.com/neutrafi/neutrafi'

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
}

export type PermissionPane = 'microphone' | 'systemAudio' | 'accessibility'

export type PluginFormat = 'AU' | 'VST3' | 'CLAP'

export interface PluginInstall {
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

function query(): URLSearchParams {
  return new URLSearchParams(typeof window === 'undefined' ? '' : window.location.search)
}

let mockMic: PermissionState | null = null

/** Test hook: forget simulated permission changes. */
export function resetHostMock(): void {
  mockMic = null
}

export async function hostAppInfo(): Promise<HostInfo> {
  if (isTauri) return invokeReal<HostInfo>('host_app_info')
  return {
    version: pkg.version,
    platform: 'browser preview',
    license: 'AGPL-3.0-only',
    sourceUrl: SOURCE_URL,
  }
}

export async function hostPermissions(): Promise<HostPermissions> {
  if (isTauri) return invokeReal<HostPermissions>('host_permissions')
  const platform = resolvePlatform()
  const asked = query().get('mockMic') as PermissionState | null
  return {
    microphone: platform === 'mac' ? (mockMic ?? asked ?? 'notDetermined') : 'unsupported',
    systemAudio: platform === 'mac' ? 'unknown' : 'unsupported',
    platform: platform === 'mac' ? 'macos' : platform === 'win' ? 'windows' : 'linux',
    canOpenSettings: platform === 'mac' || platform === 'win',
    liveCorrection: platform === 'mac',
  }
}

/** Ask the OS for microphone access (desktop: the real prompt). */
export async function hostRequestMicrophone(): Promise<PermissionState> {
  if (isTauri) {
    const result = await invokeReal<{ status: PermissionState }>('measure_request_permission')
    return result.status
  }
  mockMic = 'authorized'
  return mockMic
}

export async function hostOpenSystemSettings(pane: PermissionPane): Promise<void> {
  if (isTauri) {
    await invokeReal<void>('host_open_system_settings', { pane })
  }
  // Browser preview: there is no OS pane to open. The caller words the UI so.
}

export async function hostOpenUrl(url: string): Promise<void> {
  if (isTauri) {
    await invokeReal<void>('host_open_url', { url })
    return
  }
  window.open(url, '_blank', 'noopener,noreferrer')
}

export async function hostPluginStatus(): Promise<PluginStatus> {
  if (isTauri) return invokeReal<PluginStatus>('host_plugin_status')
  const wanted = (query().get('mockPlugin') ?? '')
    .split(',')
    .map((item) => item.trim().toLowerCase())
    .filter(Boolean)
  const table: Record<string, PluginInstall> = {
    au: {
      format: 'AU',
      path: '~/Library/Audio/Plug-Ins/Components/Neutrafi Monitor Correction.component',
      scope: 'user',
    },
    vst3: {
      format: 'VST3',
      path: '~/Library/Audio/Plug-Ins/VST3/Neutrafi Monitor Correction.vst3',
      scope: 'user',
    },
    clap: {
      format: 'CLAP',
      path: '~/Library/Audio/Plug-Ins/CLAP/Neutrafi Monitor Correction.clap',
      scope: 'user',
    },
  }
  return {
    platform: 'browser preview',
    installed: wanted.flatMap((key) => (table[key] ? [table[key]] : [])),
    scannedPaths: [
      '~/Library/Audio/Plug-Ins/Components',
      '~/Library/Audio/Plug-Ins/VST3',
      '~/Library/Audio/Plug-Ins/CLAP',
      '/Library/Audio/Plug-Ins/Components',
      '/Library/Audio/Plug-Ins/VST3',
      '/Library/Audio/Plug-Ins/CLAP',
    ],
  }
}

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
