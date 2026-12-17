/** Types and defaults for the user preferences file (`config.toml`). */
export type ThemeValue = 'system' | 'light' | 'dark'
export type DensityValue = 'comfortable' | 'compact'
export type FallbackValue = 'system' | 'priority' | 'builtin' | 'previous' | 'silence'
export type TitleBarValue = 'neutrafi' | 'system'
export type WindowButtonsValue = 'auto' | 'left' | 'right'

export interface WindowConfig {
  title_bar: TitleBarValue
  buttons: WindowButtonsValue
}

export const DEFAULT_WINDOW_CONFIG: WindowConfig = {
  title_bar: 'neutrafi',
  buttons: 'auto',
}

export interface AppearanceConfig {
  theme: ThemeValue
  accent: string
  contrast: number
  density: DensityValue
  transparency: number
}

export interface GeneralConfig {
  reminder_months: number
  launch_at_login: boolean
}

export interface HudConfig {
  osd: boolean
}

export interface PriorityOutput {
  name: string
  id?: string
}

export interface OutputsConfig {
  follow_system_output: boolean
  fallback: FallbackValue
  priority: PriorityOutput[]
  return_when_reappears: boolean
}

export interface VolumeKeysConfig {
  enabled: boolean
}

export interface RemoteConfig {
  enabled: boolean
}

export interface ExcludedApp {
  name: string
  identifier: string
}

export interface AppsConfig {
  ducking: boolean
  duck_level: number
  talk_apps: string[]
  pinned_apps: ExcludedApp[]
  hidden_apps: ExcludedApp[]
  excluded_apps: ExcludedApp[]
}

export interface UserConfig {
  version: number
  appearance: AppearanceConfig
  general: GeneralConfig
  outputs: OutputsConfig
  volume_keys: VolumeKeysConfig
  remote: RemoteConfig
  apps: AppsConfig
  hud: HudConfig
  window: WindowConfig
  shortcuts: Record<string, string>
}

export interface ConfigProblem {
  code: string
  message: string
  line?: number
  key?: string
}

export interface ConfigSnapshot {
  config: UserConfig
  path: string
  error: ConfigProblem | null
  warnings: ConfigProblem[]
}

export const DEFAULT_TALK_APPS = [
  'us.zoom.xos',
  'com.apple.FaceTime',
  'com.microsoft.teams2',
  'com.microsoft.teams',
] as const

export const MOCK_CONFIG_PATH = '~/.config/neutrafi/config.toml'

export function defaultUserConfig(): UserConfig {
  return {
    version: 1,
    appearance: {
      theme: 'system',
      accent: '#111111',
      contrast: 0,
      density: 'comfortable',
      transparency: 70,
    },
    general: { reminder_months: 3, launch_at_login: false },
    outputs: {
      follow_system_output: true,
      fallback: 'system',
      priority: [],
      return_when_reappears: false,
    },
    volume_keys: { enabled: true },
    remote: { enabled: false },
    apps: {
      ducking: true,
      duck_level: 35,
      talk_apps: [...DEFAULT_TALK_APPS],
      pinned_apps: [],
      hidden_apps: [],
      excluded_apps: [],
    },
    hud: { osd: true },
    window: { ...DEFAULT_WINDOW_CONFIG },
    shortcuts: {},
  }
}
