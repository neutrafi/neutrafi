import { ApiError } from '../api'
import type { MediaKeysStatus } from '../volumeApi'
import { activeVolume, setActiveVolume, stepActiveVolume, toggleActiveMute } from './outputs'

let mockEnabled = true

function mediaKeysStatus(): MediaKeysStatus {
  return {
    enabled: mockEnabled,
    trusted: false,
    permission: 'override',
    active: false,
    platform: 'browser',
  }
}

/** Command name to mock handler, merged into the browser mock's dispatch. */
export const volumeCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  volume_get: () => activeVolume(),
  volume_set: (args) => setActiveVolume(Number(args.level)),
  // Steps and mute change the active output's state kept by the outputs mock.
  volume_step: (args) => {
    const delta = Number(args.delta)
    if (!Number.isFinite(delta) || delta === 0 || Math.abs(delta) > 1) {
      throw new ApiError({
        code: 'volume.invalid',
        message: 'Volume step must be a non-zero value between -1 and 1.',
      })
    }
    return stepActiveVolume(delta)
  },
  volume_toggle_mute: () => toggleActiveMute(),
  media_keys_status: () => mediaKeysStatus(),
  media_keys_request_trust: () => mediaKeysStatus(),
  media_keys_set_enabled: (args) => {
    mockEnabled = Boolean(args.enabled)
    return mediaKeysStatus()
  },
}
