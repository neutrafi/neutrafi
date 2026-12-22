/** Types and defaults for the user preferences file (`config.toml`). */
type ThemeValue = 'system' | 'light' | 'dark'
type DensityValue = 'comfortable' | 'compact'
type FallbackValue = 'system' | 'priority' | 'builtin' | 'previous' | 'silence'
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

interface AppearanceConfig {
  theme: ThemeValue
  accent: string
  contrast: number
  density: DensityValue
  transparency: number
}

interface GeneralConfig {
  reminder_months: number
  launch_at_login: boolean
}

interface HudConfig {
  osd: boolean
}

export interface PriorityOutput {
  name: string
  id?: string
}

interface OutputsConfig {
  follow_system_output: boolean
  fallback: FallbackValue
  priority: PriorityOutput[]
  return_when_reappears: boolean
  /** macOS and Linux: with Neutrafi off, step aside so apps reach the output directly. */
  bit_perfect_when_off: boolean
}

interface VolumeKeysConfig {
  enabled: boolean
  /** macOS: take the keys from the system instead of listening to them. */
  take_over: boolean
}

interface EqConfig {
  online_search: boolean
}

interface RemoteConfig {
  enabled: boolean
}

interface ExcludedApp {
  name: string
  identifier: string
}

interface AppsConfig {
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
  eq: EqConfig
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

const DEFAULT_TALK_APPS = [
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
      bit_perfect_when_off: false,
    },
    volume_keys: { enabled: true, take_over: false },
    remote: { enabled: false },
    eq: { online_search: false },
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
