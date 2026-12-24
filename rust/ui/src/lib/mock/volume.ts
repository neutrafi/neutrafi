import { resolvePlatform } from '../platform'
import type { MediaKeysStatus } from '../volumeApi'
import { activeVolume, setActiveVolume, toggleActiveMute } from './outputs'

let mockEnabled = true
let mockTakeOver = false

function mediaKeysStatus(): MediaKeysStatus {
  return {
    enabled: mockEnabled,
    takeOver: mockTakeOver,
    trusted: false,
    permission: mockTakeOver ? 'override' : 'inputMonitoring',
    active: false,
    platform: resolvePlatform() === 'mac' ? 'macos' : 'browser',
  }
}

/** Command name to mock handler, merged into the browser mock's dispatch. */
export const volumeCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  volume_get: () => activeVolume(),
  volume_set: (args) => setActiveVolume(Number(args.level), args.deviceId as string | null),
  // Mute changes the active output's state kept by the outputs mock.
  volume_toggle_mute: () => toggleActiveMute(),
  media_keys_status: () => mediaKeysStatus(),
  media_keys_request_trust: () => mediaKeysStatus(),
  media_keys_set_enabled: (args) => {
    mockEnabled = Boolean(args.enabled)
    return mediaKeysStatus()
  },
  media_keys_set_take_over: (args) => {
    mockTakeOver = Boolean(args.takeOver)
    return mediaKeysStatus()
  },
}
