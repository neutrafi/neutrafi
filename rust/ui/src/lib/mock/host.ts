import pkg from '../../../package.json'
import { resolvePlatform } from '../platform'
import type { HostInfo, HostPermissions, PermissionState, PluginStatus } from '../hostApi'

// TODO(owner): confirm the public source URL (AGPL §13)
const SOURCE_URL = 'https://github.com/neutrafi/neutrafi'

interface PluginInstall {
  format: 'AU' | 'VST3' | 'CLAP'
  path: string
  scope: 'user' | 'system'
}

let mockMic: PermissionState | null = null

/** Test hook: forget simulated permission changes. */
export function resetHostMock(): void {
  mockMic = null
}

function query(): URLSearchParams {
  return new URLSearchParams(typeof window === 'undefined' ? '' : window.location.search)
}

function hostAppInfo(): HostInfo {
  return {
    version: pkg.version,
    platform: 'browser preview',
    license: 'AGPL-3.0-only',
    sourceUrl: SOURCE_URL,
  }
}

function hostPermissions(): HostPermissions {
  const platform = resolvePlatform()
  const asked = query().get('mockMic') as PermissionState | null
  return {
    microphone:
      platform === 'mac'
        ? (mockMic ?? asked ?? 'notDetermined')
        : platform === 'win'
          ? (mockMic ?? asked ?? 'authorized')
          : 'unsupported',
    systemAudio: platform === 'mac' ? 'unknown' : 'unsupported',
    platform: platform === 'mac' ? 'macos' : platform === 'win' ? 'windows' : 'linux',
    canOpenSettings: platform === 'mac' || platform === 'win',
    liveCorrection: true,
    roomMeasurement: true,
    bitPerfect: platform !== 'win',
  }
}

function requestMicrophone(): { status: PermissionState } {
  mockMic = 'authorized'
  return { status: mockMic }
}

function openUrl(url: string): void {
  window.open(url, '_blank', 'noopener,noreferrer')
}

function pluginStatus(): PluginStatus {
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

/** Command name to mock handler, merged into the browser mock's dispatch. */
export const hostCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  host_app_info: () => hostAppInfo(),
  host_permissions: () => hostPermissions(),
  measure_request_permission: () => requestMicrophone(),
  // Browser preview: there is no OS pane to open. The caller words the UI so.
  host_open_system_settings: () => undefined,
  host_open_url: (args) => openUrl(String(args.url)),
  media_keys_request_trust: () => undefined,
  host_plugin_status: () => pluginStatus(),
}
