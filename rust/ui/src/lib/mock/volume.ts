import type { MediaKeysStatus } from '../volumeApi'

let mockEnabled = true

/** Command name to mock handler, merged into the browser mock's dispatch. */
export const volumeCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  // No OS volume in the browser: nothing to report.
  volume_get: () => null,
  media_keys_status: (): MediaKeysStatus => ({
    enabled: mockEnabled,
    trusted: false,
    active: false,
    platform: 'browser',
  }),
  media_keys_set_enabled: (args): MediaKeysStatus => {
    mockEnabled = Boolean(args.enabled)
    return { enabled: mockEnabled, trusted: false, active: false, platform: 'browser' }
  },
}
