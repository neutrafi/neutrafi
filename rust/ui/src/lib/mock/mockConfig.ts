import { mockState } from './mockState'
import type { ConfigProblem, ConfigSnapshot, UserConfig } from '../configTypes'
import { defaultUserConfig, MOCK_CONFIG_PATH } from '../configTypes'
import { MOCK_CONFIG_KEY } from './mockFixtures'

export function cloneConfigValue<T>(value: T): T {
  return structuredClone(value)
}

export function loadMockConfig(): UserConfig {
  if (mockState.mockConfig) return mockState.mockConfig
  const defaults = defaultUserConfig()
  try {
    const raw = window.localStorage.getItem(MOCK_CONFIG_KEY)
    if (raw) {
      const stored = JSON.parse(raw) as Partial<UserConfig>
      mockState.mockConfig = {
        ...defaults,
        ...stored,
        appearance: { ...defaults.appearance, ...stored.appearance },
        general: { ...defaults.general, ...stored.general },
        outputs: { ...defaults.outputs, ...stored.outputs },
        volume_keys: { ...defaults.volume_keys, ...stored.volume_keys },
        remote: { ...defaults.remote, ...stored.remote },
        eq: { ...defaults.eq, ...stored.eq },
        apps: { ...defaults.apps, ...stored.apps },
        hud: { ...defaults.hud, ...stored.hud },
        window: { ...defaults.window, ...stored.window },
        shortcuts: { ...defaults.shortcuts, ...stored.shortcuts },
      }
      return mockState.mockConfig
    }
  } catch {
    // Unreadable preview config falls back to defaults.
  }
  mockState.mockConfig = defaults
  return mockState.mockConfig
}

export function saveMockConfig(config: UserConfig): void {
  mockState.mockConfig = config
  try {
    window.localStorage.setItem(MOCK_CONFIG_KEY, JSON.stringify(config))
  } catch {
    // Storage unavailable: preview state lasts for this page only.
  }
}

export function mockConfigSnapshot(): ConfigSnapshot {
  return {
    config: cloneConfigValue(loadMockConfig()),
    path: MOCK_CONFIG_PATH,
    error: mockState.mockConfigProblem ? { ...mockState.mockConfigProblem } : null,
    warnings: [],
  }
}

/** Test hook: make the preview's config file look invalid. */
export function mockSetConfigProblem(problem: ConfigProblem | null): void {
  mockState.mockConfigProblem = problem
}

/** Test hook: give one shortcut row a registration error in the preview. */
export function mockSetShortcutError(keys: string, error: string | null): void {
  if (error === null) delete mockState.mockShortcutErrors[keys]
  else mockState.mockShortcutErrors = { ...mockState.mockShortcutErrors, [keys]: error }
}

/** Test hook: make the preview's login item update fail. */
export function mockSetLaunchAtLoginError(error: string | null): void {
  mockState.mockLaunchAtLoginError = error
}

/** Test hook: simulate a listener start failure reported by remote_status. */
export function mockSetRemoteError(error: string | null): void {
  mockState.remoteError = error
}

export function setMockRemotePreference(enabled: boolean): void {
  const next = loadMockConfig()
  next.remote = { ...next.remote, enabled }
  saveMockConfig(next)
}
