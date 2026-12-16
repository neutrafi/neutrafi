/**
 * Liquid Glass theme math (design/figcraft/pages/28-liquid-glass.mjs).
 *
 * Pure colour helpers plus the derived systems the product owner approved:
 *   - seven accent presets with their exact per-mode values; a custom colour
 *     is derived (hover/pressed/foreground/focus/subtle) with a WCAG guard,
 *     ported from the retired design/figcraft/pages/_ui.mjs (git history);
 *   - continuous contrast, interpolating the text/border/surface roles from
 *     the Liquid Glass values (0) to High Contrast Pro / dirI (100);
 *   - native window glass detection (vibrancy, Mica) for the root element.
 *
 * Data-viz colours are deliberately absent: they never follow the accent and
 * are never interpolated.
 */
import { isTauri } from './api'

export type ThemePreference = 'system' | 'light' | 'dark'
export type ResolvedTheme = 'light' | 'dark'
export type Density = 'comfortable' | 'compact'

export interface AppearanceSettings {
  theme: ThemePreference
  /** Canonical accent hex (a preset seed or a custom colour). */
  accent: string
  contrast: number
  density: Density
  /** Window glass, 0 (solid) to 100 (most of the native material shows). */
  transparency: number
}

export interface AccentPreset {
  name: string
  /** Stored value; the light-mode accent. */
  hex: string
  light: string
  dark: string
  /** Second gradient stop (knob arc, level bars). */
  light2: string
  dark2: string
  /** Label colour on the accent fill. */
  onLight: string
  onDark: string
}

export interface DerivedAccent {
  accent: string
  accent2: string
  hover: string
  pressed: string
  fg: string
  focus: string
  subtle: string
  subtleFg: string
  base: string
}

interface Rgb {
  r: number
  g: number
  b: number
  a: number
}

function accentPreset(
  name: string,
  dark: [string, string, string],
  light: [string, string, string],
): AccentPreset {
  return {
    name,
    hex: light[0],
    light: light[0],
    dark: dark[0],
    light2: light[1],
    dark2: dark[1],
    onLight: light[2],
    onDark: dark[2],
  }
}

/** ACCENTS in 28-liquid-glass.mjs: [accent, accent2, label-on-accent] per mode. */
export const ACCENT_PRESETS: ReadonlyArray<AccentPreset> = [
  accentPreset('Graphite', ['#FFFFFF', '#8A8A8A', '#111111'], ['#111111', '#8C8C8C', '#FFFFFF']),
  accentPreset('Blue', ['#0A84FF', '#64D2FF', '#FFFFFF'], ['#007AFF', '#32ADE6', '#FFFFFF']),
  accentPreset('Indigo', ['#6E6BFF', '#B38CFF', '#FFFFFF'], ['#5856D6', '#8E6BEF', '#FFFFFF']),
  accentPreset('Violet', ['#BF5AF2', '#FF7AD9', '#FFFFFF'], ['#9A3FD0', '#D65BB5', '#FFFFFF']),
  accentPreset('Pink', ['#FF4F9A', '#FF9F6B', '#FFFFFF'], ['#D6246E', '#F06A4A', '#FFFFFF']),
  accentPreset('Amber', ['#FF9F0A', '#FFD60A', '#1A1200'], ['#C76A00', '#F09A00', '#FFFFFF']),
  accentPreset('Teal', ['#30D5C8', '#64D2FF', '#00201D'], ['#0A8F8A', '#0FA3B1', '#FFFFFF']),
]

export const DEFAULT_ACCENT = ACCENT_PRESETS[0].hex
/** Old defaults saved by earlier installs: Daylight Studio, then the old Graphite. */
const LEGACY_DEFAULT_ACCENTS = ['#1E5AC8', '#3A3A3C']
export const WHITE = '#FFFFFF'
export const INK_DARK = '#111111'
export const STORAGE_KEY = 'neutrafi.appearance.v1'

export const DEFAULT_APPEARANCE: AppearanceSettings = {
  theme: 'system',
  accent: DEFAULT_ACCENT,
  contrast: 0,
  density: 'comfortable',
  transparency: 70,
}

/**
 * Window paint alpha at full transparency. The native material behind the
 * page (vibrancy, Mica) is itself a tinted blur, so text is read against that,
 * never against the raw desktop.
 */
const MIN_WINDOW_ALPHA: Record<ResolvedTheme, number> = { light: 0.4, dark: 0.3 }

/** Alpha of the window paint over the native material; contrast pulls it back to solid. */
export function windowAlpha(mode: ResolvedTheme, transparency: number, contrast: number): number {
  const glass = 1 - (1 - MIN_WINDOW_ALPHA[mode]) * clamp01(transparency / 100)
  return glass + (1 - glass) * clamp01(contrast / 100)
}

/** Solid window colour per mode; accent derivation measures against it. */
export const SURFACE_BY_MODE: Record<ResolvedTheme, string> = {
  light: '#FFFFFF',
  dark: '#000000',
}

/** Text, border and surface roles interpolated by the contrast slider. */
export const CONTRAST_ROLES = [
  'surface.base',
  'surface.window',
  'surface.raised',
  'surface.sunken',
  'surface.overlay',
  'border.subtle',
  'border.default',
  'border.strong',
  'text.primary',
  'text.secondary',
  'text.tertiary',
] as const

export type ContrastRole = (typeof CONTRAST_ROLES)[number]

/**
 * Liquid Glass values (BASE in 28-liquid-glass.mjs), mirrored in styles.css.
 * `surface.window` is the translucent glass over native vibrancy; `surface.base`
 * is its solid fallback. The window alpha and text greys are stronger than the
 * render so text keeps 4.5:1 over a pure white or black desktop (theme.test.ts).
 * Raised and overlay surfaces are glass too; overlays get a backdrop blur in
 * styles.css so their text never sits on unblurred content. Every neutral is
 * untinted (true black and pure white default).
 */
export const GLASS_TOKENS: Record<ResolvedTheme, Record<ContrastRole, string>> = {
  light: {
    'surface.base': '#FFFFFF',
    'surface.window': '#FFFFFFD6',
    'surface.raised': '#FFFFFFB8',
    'surface.sunken': '#0000000F',
    'surface.overlay': '#F7F7F7E6',
    'border.subtle': '#00000017',
    'border.default': '#00000024',
    'border.strong': '#0000008C',
    'text.primary': '#000000',
    'text.secondary': '#3D3D3D',
    'text.tertiary': '#5C5C5C',
  },
  dark: {
    'surface.base': '#000000',
    'surface.window': '#000000E6',
    'surface.raised': '#FFFFFF14',
    'surface.sunken': '#00000047',
    'surface.overlay': '#121212E0',
    'border.subtle': '#FFFFFF1A',
    'border.default': '#FFFFFF29',
    'border.strong': '#FFFFFF6B',
    'text.primary': '#FFFFFF',
    'text.secondary': '#CFCFCF',
    'text.tertiary': '#A3A3A3',
  },
}

/** High Contrast Pro (dirI) values, mirrored from directions-extra.json. */
export const DIRI_TOKENS: Record<ResolvedTheme, Record<ContrastRole, string>> = {
  light: {
    'surface.base': '#FFFFFF',
    'surface.window': '#FFFFFF',
    'surface.raised': '#F7F7F7',
    'surface.sunken': '#EDEDED',
    'surface.overlay': '#FFFFFF',
    'border.subtle': '#D6D6D6',
    'border.default': '#8A8A8A',
    'border.strong': '#4A4A4A',
    'text.primary': '#000000',
    'text.secondary': '#333333',
    'text.tertiary': '#4F4F4F',
  },
  dark: {
    'surface.base': '#000000',
    'surface.window': '#000000',
    'surface.raised': '#0C0C0C',
    'surface.sunken': '#000000',
    'surface.overlay': '#121212',
    'border.subtle': '#2E2E2E',
    'border.default': '#4A4A4A',
    'border.strong': '#B8B8B8',
    'text.primary': '#FFFFFF',
    'text.secondary': '#E0E0E0',
    'text.tertiary': '#C8C8C8',
  },
}

const ROLE_CSS_VARIABLES: Record<ContrastRole, string> = {
  'surface.base': '--nf-color-surface-base',
  'surface.window': '--nf-color-surface-window',
  'surface.raised': '--nf-color-surface-raised',
  'surface.sunken': '--nf-color-surface-sunken',
  'surface.overlay': '--nf-color-surface-overlay',
  'border.subtle': '--nf-color-border-subtle',
  'border.default': '--nf-color-border-default',
  'border.strong': '--nf-color-border-strong',
  'text.primary': '--nf-color-text-primary',
  'text.secondary': '--nf-color-text-secondary',
  'text.tertiary': '--nf-color-text-tertiary',
}

function clamp(value: number, low: number, high: number): number {
  return Math.min(high, Math.max(low, value))
}

function clamp01(value: number): number {
  return clamp(value, 0, 1)
}

/** Parse #RGB, #RRGGBB or #RRGGBBAA into 0–255 RGB (alpha ignored). */
export function parseHex(hex: string): Rgb | null {
  const value = hex.trim().replace(/^#/, '')
  if (!/^(?:[0-9a-f]{3}|[0-9a-f]{4}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(value)) return null
  const expanded =
    value.length === 3 || value.length === 4
      ? value
          .slice(0, 3)
          .split('')
          .map((character) => character + character)
          .join('')
      : value.slice(0, 6)
  if (expanded.length !== 6) return null
  const alpha =
    value.length === 4
      ? parseInt(value.slice(3, 4).repeat(2), 16)
      : value.length === 8
        ? parseInt(value.slice(6, 8), 16)
        : 255
  return {
    r: parseInt(expanded.slice(0, 2), 16),
    g: parseInt(expanded.slice(2, 4), 16),
    b: parseInt(expanded.slice(4, 6), 16),
    a: alpha,
  }
}

export function toHex(rgb: Rgb): string {
  const channel = (value: number) =>
    Math.round(clamp(value, 0, 255))
      .toString(16)
      .padStart(2, '0')
      .toUpperCase()
  const alpha = Math.round(clamp(rgb.a, 0, 255))
  return `#${channel(rgb.r)}${channel(rgb.g)}${channel(rgb.b)}${alpha < 255 ? channel(alpha) : ''}`
}

export function normalizeHex(hex: string): string | null {
  const parsed = parseHex(hex)
  return parsed ? toHex(parsed) : null
}

function rgbToHsl({ r, g, b }: Rgb): { h: number; s: number; l: number } {
  const red = r / 255
  const green = g / 255
  const blue = b / 255
  const max = Math.max(red, green, blue)
  const min = Math.min(red, green, blue)
  const l = (max + min) / 2
  if (max === min) return { h: 0, s: 0, l }
  const delta = max - min
  const s = l > 0.5 ? delta / (2 - max - min) : delta / (max + min)
  let h: number
  if (max === red) h = (green - blue) / delta + (green < blue ? 6 : 0)
  else if (max === green) h = (blue - red) / delta + 2
  else h = (red - green) / delta + 4
  return { h: h / 6, s, l }
}

function hslToRgb({ h, s, l }: { h: number; s: number; l: number }): Rgb {
  if (s === 0) {
    const value = l * 255
    return { r: value, g: value, b: value, a: 255 }
  }
  const q = l < 0.5 ? l * (1 + s) : l + s - l * s
  const p = 2 * l - q
  const hue = (t: number) => {
    let value = t
    if (value < 0) value += 1
    if (value > 1) value -= 1
    if (value < 1 / 6) return p + (q - p) * 6 * value
    if (value < 1 / 2) return q
    if (value < 2 / 3) return p + (q - p) * (2 / 3 - value) * 6
    return p
  }
  return {
    r: hue(h + 1 / 3) * 255,
    g: hue(h) * 255,
    b: hue(h - 1 / 3) * 255,
    a: 255,
  }
}

function srgbToLinear(channel: number): number {
  const value = channel / 255
  return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4
}

/** WCAG 2.x relative luminance. */
export function relativeLuminance(hex: string): number {
  const rgb = parseHex(hex)
  if (!rgb) return 0
  return 0.2126 * srgbToLinear(rgb.r) + 0.7152 * srgbToLinear(rgb.g) + 0.0722 * srgbToLinear(rgb.b)
}

/** WCAG 2.x contrast ratio, 1–21. Accepts hex colours. */
export function wcagContrast(a: string, b: string): number {
  const first = relativeLuminance(a)
  const second = relativeLuminance(b)
  const lighter = Math.max(first, second)
  const darker = Math.min(first, second)
  return (lighter + 0.05) / (darker + 0.05)
}

/** sRGB channel mix, k = 0 returns `from`, k = 1 returns `to`. */
export function mixHex(from: string, to: string, k: number): string {
  const a = parseHex(from)
  const b = parseHex(to)
  if (!a || !b) return from
  const t = clamp01(k)
  return toHex({
    r: a.r + (b.r - a.r) * t,
    g: a.g + (b.g - a.g) * t,
    b: a.b + (b.b - a.b) * t,
    a: a.a + (b.a - a.a) * t,
  })
}

function shiftLightness(hex: string, delta: number): string {
  const rgb = parseHex(hex)
  if (!rgb) return hex
  const hsl = rgbToHsl(rgb)
  return toHex(hslToRgb({ ...hsl, l: clamp01(hsl.l + delta) }))
}

function ensureContrast(
  value: string,
  against: string,
  target: number,
  prefer: 'lighten' | 'darken' | 'auto',
): string {
  if (wcagContrast(value, against) >= target) return normalizeHex(value) ?? value
  const base = parseHex(value) ?? { r: 0, g: 0, b: 0, a: 255 }
  const hsl = rgbToHsl(base)
  const againstLuminance = relativeLuminance(against)
  const directions =
    prefer === 'lighten'
      ? [1]
      : prefer === 'darken'
        ? [-1]
        : againstLuminance > 0.18
          ? [-1, 1]
          : [1, -1]
  for (const direction of directions) {
    for (let step = 1; step <= 60; step += 1) {
      const lightness = hsl.l + direction * step * 0.02
      const candidate = toHex(hslToRgb({ ...hsl, l: clamp01(lightness) }))
      if (wcagContrast(candidate, against) >= target) return candidate
      if (lightness <= 0 || lightness >= 1) break
    }
  }
  return againstLuminance > 0.18 ? '#000000' : WHITE
}

function pickOnAccent(accent: string): string {
  return wcagContrast(WHITE, accent) >= wcagContrast(INK_DARK, accent) ? WHITE : INK_DARK
}

/** The preset a stored accent belongs to, matched by any of its mode values. */
export function findAccentPreset(hex: string): AccentPreset | undefined {
  const normalized = normalizeHex(hex) ?? hex
  return ACCENT_PRESETS.find((item) =>
    [item.light, item.dark].some((value) => normalizeHex(value) === normalized),
  )
}

/** Resolve the per-theme seed for a preset; custom hexes pass through. */
export function accentSeedFor(hex: string, mode: ResolvedTheme): string {
  return findAccentPreset(hex)?.[mode] ?? hex
}

/** A custom colour, adjusted to >=4.5:1 on-accent text and >=3:1 vs the surface. */
function customAccent(seed: string, mode: ResolvedTheme, surface: string) {
  let accent = ensureContrast(seed, surface, 3, mode === 'light' ? 'darken' : 'lighten')
  let fg = pickOnAccent(accent)
  if (wcagContrast(fg, accent) < 4.5) {
    accent = ensureContrast(accent, fg, 4.5, fg === WHITE ? 'darken' : 'lighten')
    fg = pickOnAccent(accent)
  }
  accent = ensureContrast(accent, surface, 3, mode === 'light' ? 'darken' : 'lighten')
  fg = pickOnAccent(accent)

  const tune = (candidate: string): string => {
    let value = ensureContrast(candidate, surface, 3, mode === 'light' ? 'darken' : 'lighten')
    if (wcagContrast(fg, value) < 4.5) {
      value = ensureContrast(value, fg, 4.5, fg === WHITE ? 'darken' : 'lighten')
    }
    if (wcagContrast(value, surface) < 3) {
      value = ensureContrast(value, surface, 3, mode === 'light' ? 'darken' : 'lighten')
    }
    return value
  }

  return {
    accent,
    accent2: accent,
    fg,
    hover: tune(shiftLightness(accent, mode === 'light' ? -0.06 : 0.05)),
    pressed: tune(shiftLightness(accent, mode === 'light' ? -0.12 : -0.04)),
  }
}

function presetStates(accent: string, mode: ResolvedTheme) {
  const light = mode === 'light'
  // Black cannot get darker nor white lighter, so those move the other way.
  const luminance = relativeLuminance(accent)
  if (light && luminance < 0.01) {
    return { hover: shiftLightness(accent, 0.11), pressed: shiftLightness(accent, 0.2) }
  }
  if (!light && luminance > 0.99) {
    return { hover: shiftLightness(accent, -0.08), pressed: shiftLightness(accent, -0.14) }
  }
  return {
    hover: shiftLightness(accent, light ? -0.06 : 0.05),
    pressed: shiftLightness(accent, light ? -0.12 : -0.04),
  }
}

/**
 * Derive the accent family for one theme. Presets keep the owner-approved
 * values (accent, second stop, label colour); a custom colour is adjusted to
 * >=4.5:1 on-accent text and >=3:1 accent-vs-surface. Focus is always
 * >=4.5:1 against the surface.
 */
export function deriveAccent(
  baseHex: string,
  options: { mode?: ResolvedTheme; surface?: string } = {},
): DerivedAccent {
  const mode = options.mode ?? 'light'
  const surface = options.surface ?? SURFACE_BY_MODE[mode]
  const preset = findAccentPreset(baseHex)
  const family = preset
    ? {
        accent: preset[mode],
        accent2: mode === 'light' ? preset.light2 : preset.dark2,
        fg: mode === 'light' ? preset.onLight : preset.onDark,
        ...presetStates(preset[mode], mode),
      }
    : customAccent(baseHex, mode, surface)
  const { accent } = family
  const focus = ensureContrast(accent, surface, 4.5, mode === 'light' ? 'darken' : 'lighten')
  const subtle = mixHex(surface, accent, mode === 'light' ? 0.14 : 0.18)
  const subtleFg = ensureContrast(accent, subtle, 4.5, mode === 'light' ? 'darken' : 'lighten')
  return { ...family, focus, subtle, subtleFg, base: accent }
}

/** Interpolate the text/border/surface roles between Liquid Glass (0) and dirI (100). */
export function interpolateThemeTokens(
  mode: ResolvedTheme,
  contrast: number,
): Record<ContrastRole, string> {
  const ratio = clamp(contrast, 0, 100) / 100
  const result = {} as Record<ContrastRole, string>
  for (const role of CONTRAST_ROLES) {
    result[role] = mixHex(GLASS_TOKENS[mode][role], DIRI_TOKENS[mode][role], ratio)
  }
  return result
}

/** Resolve system preference to a concrete light/dark mode. */
export function resolveMode(preference: ThemePreference, systemDark: boolean): ResolvedTheme {
  if (preference === 'light' || preference === 'dark') return preference
  return systemDark ? 'dark' : 'light'
}

/** The contrast-derived ratio readout used in Settings › Appearance. */
export function contrastReadout(mode: ResolvedTheme, contrast: number) {
  const tokens = interpolateThemeTokens(mode, contrast)
  return {
    text: wcagContrast(tokens['text.primary'], tokens['surface.base']),
    secondaryText: wcagContrast(tokens['text.secondary'], tokens['surface.base']),
    border: wcagContrast(tokens['border.strong'], tokens['surface.base']),
  }
}

/** Hard guard used by the custom accent input and persistence. */
export function isHexColour(value: string): boolean {
  return /^#(?:[0-9a-f]{3}|[0-9a-f]{6})$/i.test(value.trim())
}

/** Apply the appearance to a document root and return the resolved values. */
export function applyAppearance(
  root: HTMLElement,
  settings: AppearanceSettings,
  mode: ResolvedTheme,
): DerivedAccent {
  const contrast = clamp(Number.isFinite(settings.contrast) ? settings.contrast : 0, 0, 100)
  const tokens = interpolateThemeTokens(mode, contrast)
  const accent = deriveAccent(settings.accent, { mode, surface: tokens['surface.base'] })

  root.dataset.theme = settings.theme
  root.dataset.mode = mode
  root.dataset.contrast = String(Math.round(contrast))
  root.dataset.density = settings.density
  root.dataset.accent = findAccentPreset(settings.accent)?.name.toLowerCase() ?? 'custom'
  root.style.colorScheme = mode
  root.style.setProperty('--nf-contrast', String(contrast))
  for (const role of CONTRAST_ROLES) {
    root.style.setProperty(ROLE_CSS_VARIABLES[role], tokens[role])
  }
  const transparency = clamp(
    Number.isFinite(settings.transparency)
      ? settings.transparency
      : DEFAULT_APPEARANCE.transparency,
    0,
    100,
  )
  root.dataset.transparency = String(Math.round(transparency))
  const windowRgb = parseHex(tokens['surface.window'])
  if (windowRgb) {
    root.style.setProperty(
      ROLE_CSS_VARIABLES['surface.window'],
      toHex({ ...windowRgb, a: windowAlpha(mode, transparency, contrast) * 255 }),
    )
  }
  root.style.setProperty('--accent', accent.accent)
  root.style.setProperty('--accent-2', accent.accent2)
  root.style.setProperty('--accent-hover', accent.hover)
  root.style.setProperty('--accent-pressed', accent.pressed)
  root.style.setProperty('--accent-fg', accent.fg)
  root.style.setProperty('--accent-subtle', accent.subtle)
  root.style.setProperty('--accent-subtle-fg', accent.subtleFg)
  root.style.setProperty('--accent-focus', accent.focus)
  return accent
}

function coerceAppearance(value: unknown): AppearanceSettings {
  if (!value || typeof value !== 'object') return { ...DEFAULT_APPEARANCE }
  const record = value as Record<string, unknown>
  const theme =
    record.theme === 'light' || record.theme === 'dark' || record.theme === 'system'
      ? record.theme
      : DEFAULT_APPEARANCE.theme
  const stored =
    typeof record.accent === 'string' && isHexColour(record.accent)
      ? normalizeHex(record.accent)
      : null
  // Installs that never chose an accent saved an old default; move them to Graphite.
  const accent = stored && !LEGACY_DEFAULT_ACCENTS.includes(stored) ? stored : DEFAULT_ACCENT
  const contrastValue = Number(record.contrast)
  const contrast = Number.isFinite(contrastValue)
    ? clamp(Math.round(contrastValue), 0, 100)
    : DEFAULT_APPEARANCE.contrast
  const density = record.density === 'compact' ? 'compact' : 'comfortable'
  const transparencyValue = Number(record.transparency)
  const transparency =
    record.transparency !== undefined && Number.isFinite(transparencyValue)
      ? clamp(Math.round(transparencyValue), 0, 100)
      : DEFAULT_APPEARANCE.transparency
  return { theme, accent, contrast, density, transparency }
}

export function loadAppearance(): AppearanceSettings {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY)
    if (!raw) return { ...DEFAULT_APPEARANCE }
    return coerceAppearance(JSON.parse(raw))
  } catch {
    return { ...DEFAULT_APPEARANCE }
  }
}

export function saveAppearance(settings: AppearanceSettings): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(settings))
  } catch {
    // Storage can be unavailable (private mode, disabled). The app still works.
  }
}

export type GlassView = 'main' | 'popover' | 'osd'
export type GlassOs = 'mac' | 'win' | 'linux'

export function osFromUserAgent(userAgent: string): GlassOs {
  if (/Macintosh|Mac OS X/.test(userAgent)) return 'mac'
  if (/Windows/.test(userAgent)) return 'win'
  return 'linux'
}

/**
 * Whether a window sits on a native material. Mirrors `glass::apply` in
 * apps/desktop/src/glass.rs: macOS vibrancy on every window; Mica (or Acrylic
 * on Windows 10) on every window; nothing on Linux.
 */
export function hasNativeGlass(os: GlassOs): boolean {
  return os === 'mac' || os === 'win'
}

/**
 * Mark the root with its OS, view and, inside the desktop app, whether a
 * native material is behind the page (`data-glass="native"`). Without it the
 * CSS paints solid surfaces, so a missing effect never leaves text over the
 * raw desktop.
 */
export function applyGlass(root: HTMLElement, view: GlassView): void {
  const os = osFromUserAgent(navigator.userAgent)
  root.dataset.os = os
  root.dataset.view = view
  if (isTauri && hasNativeGlass(os)) root.dataset.glass = 'native'
}
