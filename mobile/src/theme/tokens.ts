/**
 * Liquid Glass mobile tokens.
 *
 * Values follow the Liquid Glass design: base colours, accents and the card /
 * capsule / edge / lift / spec / glow recipes, with the mobile layout. Text greys and status text colours
 * are the AA-safe values the desktop app ships. The companion app owns its
 * implementation and does not link GPL code; see `NOTICE`. Sizes follow the
 * 390 × 844 design reference and the 44 pt minimum touch target.
 *
 * React Native has no backdrop blur, so glass is a translucent gradient fill
 * (`backgroundImage`), a rim that is bright on top and fades down (per-side
 * border colours) and layered native shadows plus a 1 px inner specular line
 * (`boxShadow`).
 */
import { Platform } from 'react-native'

export type ThemeMode = 'light' | 'dark'
export type AccentName = 'Graphite' | 'Blue' | 'Indigo' | 'Violet' | 'Pink' | 'Amber' | 'Teal'

/** ACCENTS in 28-liquid-glass.mjs: [accent, second stop, label on accent] per mode. */
export const ACCENTS: Record<AccentName, Record<ThemeMode, readonly [string, string, string]>> = {
  Graphite: { dark: ['#FFFFFF', '#AEAEAE', '#111111'], light: ['#111111', '#8C8C8C', '#FFFFFF'] },
  Blue: { dark: ['#0A84FF', '#64D2FF', '#FFFFFF'], light: ['#007AFF', '#32ADE6', '#FFFFFF'] },
  Indigo: { dark: ['#6E6BFF', '#B38CFF', '#FFFFFF'], light: ['#5856D6', '#8E6BEF', '#FFFFFF'] },
  Violet: { dark: ['#BF5AF2', '#FF7AD9', '#FFFFFF'], light: ['#9A3FD0', '#D65BB5', '#FFFFFF'] },
  Pink: { dark: ['#FF4F9A', '#FF9F6B', '#FFFFFF'], light: ['#D6246E', '#F06A4A', '#FFFFFF'] },
  Amber: { dark: ['#FF9F0A', '#FFD60A', '#1A1200'], light: ['#C76A00', '#F09A00', '#FFFFFF'] },
  Teal: { dark: ['#30D5C8', '#64D2FF', '#00201D'], light: ['#0A8F8A', '#0FA3B1', '#FFFFFF'] },
}

export const DEFAULT_ACCENT: AccentName = 'Graphite'

/** One glass layer: gradient fill, rim colours (top, sides, bottom) and shadow stack. */
export interface GlassLayer {
  color: string
  fill: string
  rim: readonly [string, string, string]
  shadow: string
}

export interface Theme {
  mode: ThemeMode
  accentName: AccentName
  color: {
    /** Solid app backdrop under every screen. */
    base: string
    ink: string
    inkSecondary: string
    inkTertiary: string
    accent: string
    accent2: string
    accentHi: string
    /** Accent used as text: accentHi on dark glass, the accent itself on light. */
    accentInk: string
    onAccent: string
    /** Status text (AA on glass). */
    live: string
    warning: string
    danger: string
    hairline: string
    border: string
    borderStrong: string
    track: string
    grid: string
    axis: string
    scrim: string
    /** Black drop-shadow and inner-shade ink. */
    shadow: string
    /** White specular and rim highlight, in both modes. */
    highlight: string
    /** Ink drawn on a signal-coloured dot or fill, such as a check mark. */
    onSignal: string
  }
  /** Vivid status colours for dots, tints, glows and meters (BASE good / warn / danger). */
  signal: { live: string; warning: string; danger: string }
  /** Hardware illustration colours (speaker and volume knob). */
  illustration: {
    cabinetTop: string
    cabinetBottom: string
    cone: string
    dust: string
    phoneTop: string
    phoneBottom: string
    knobTop: string
    knobBottom: string
  }
  glass: {
    /** backgroundImage for the app backdrop. */
    backdrop: string
    card: GlassLayer
    control: GlassLayer
    /** Tab bar, sheets and overlays: opaque, because there is no blur behind them. */
    bar: GlassLayer
    well: { color: string; shadow: string }
    accentFill: string
    accentShadow: string
    thumb: string
    thumbOn: string
    thumbShadow: string
  }
  /** Status tint opacities: [fill top, fill bottom, rim]. */
  tint: readonly [number, number, number]
  /** Glow strength: light mode glows are softer (glowK). */
  glowK: number
  radius: {
    tile: number
    field: number
    card: number
    sheet: number
    full: number
  }
  font: {
    sans: string
    mono: string
  }
  type: {
    display: number
    title: number
    section: number
    body: number
    label: number
    meta: number
    eyebrow: number
    data: number
  }
  space: (n: number) => number
}

/** `#RRGGBB` plus opacity as `#RRGGBBAA`. */
export function alpha(hex: string, a: number): string {
  const byte = Math.round(Math.min(1, Math.max(0, a)) * 255)
  return `${hex.slice(0, 7)}${byte.toString(16).padStart(2, '0').toUpperCase()}`
}

function rgb(hex: string): [number, number, number] {
  return [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) as [number, number, number]
}

/** Linear mix of two `#RRGGBB` colours; t = 0 gives `a`. */
function mixHex(a: string, b: string, t: number): string {
  const [ar, ag, ab] = rgb(a)
  const [br, bg, bb] = rgb(b)
  const ch = (x: number, y: number) =>
    Math.round(x + (y - x) * t)
      .toString(16)
      .padStart(2, '0')
  return `#${ch(ar, br)}${ch(ag, bg)}${ch(ab, bb)}`.toUpperCase()
}

function luminance(hex: string): number {
  const [r, g, b] = rgb(hex).map((v) => {
    const c = v / 255
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4
  })
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

export function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x)
  return (hi + 0.05) / (lo + 0.05)
}

const rgba = (hex: string, a: number) => {
  const [r, g, b] = rgb(hex)
  return `rgba(${r}, ${g}, ${b}, ${Number(a.toFixed(3))})`
}
const vgrad = (top: string, bottom: string) => `linear-gradient(180deg, ${top}, ${bottom})`
type ShadowLayer = readonly [number, number, number]
const shadows = (layers: readonly ShadowLayer[], color: string, k: number) =>
  layers.map(([a, y, r]) => `0px ${y}px ${r}px ${rgba(color, a * k)}`).join(', ')

/** ELEVATION in 28-liquid-glass.mjs: [opacity, y, radius] per layer. */
const ELEVATION: Record<1 | 2 | 3, readonly ShadowLayer[]> = {
  1: [
    [0.5, 1, 2],
    [0.35, 3, 10],
  ],
  2: [
    [0.3, 1, 2],
    [0.45, 10, 28],
  ],
  3: [
    [0.35, 1, 3],
    [0.5, 14, 36],
    [0.6, 36, 80],
  ],
}

/** BASE in 28-liquid-glass.mjs. */
const BASE = {
  dark: {
    ink: '#FFFFFF',
    ink2: '#D1D1D1',
    ink3: '#B4B4B4',
    base: '#000000',
    backdropTop: '#101010',
    backdropBottom: '#000000',
    cardTop: 0.1,
    cardBot: 0.04,
    ctrlTop: 0.2,
    ctrlBot: 0.08,
    edgeTop: 0.42,
    edgeBot: 0.08,
    barTop: '#1F1F1F',
    barBot: '#121212',
    track: '#FFFFFF',
    trackA: 0.14,
    good: '#30D158',
    warn: '#FFD60A',
    bad: '#FF453A',
    live: '#4ADE80',
    warning: '#FFD60A',
    danger: '#FF8A80',
    shadow: '#000000',
    shadowA: 0.55,
    glowK: 1,
    hi: 0.3,
    tint: [0.16, 0.08, 0.3] as const,
  },
  light: {
    ink: '#000000',
    ink2: '#484848',
    ink3: '#5A5A5A',
    base: '#FFFFFF',
    backdropTop: '#FFFFFF',
    backdropBottom: '#EBEBEB',
    cardTop: 0.82,
    cardBot: 0.5,
    ctrlTop: 0.96,
    ctrlBot: 0.7,
    edgeTop: 1,
    edgeBot: 0.4,
    barTop: '#FFFFFF',
    barBot: '#F5F5F5',
    track: '#000000',
    trackA: 0.08,
    good: '#248A3D',
    warn: '#C26A00',
    bad: '#D70015',
    live: '#1D7A35',
    warning: '#8A5A00',
    danger: '#C41A1A',
    shadow: '#000000',
    shadowA: 0.28,
    glowK: 0.65,
    hi: 0.95,
    tint: [0.12, 0.06, 0.22] as const,
  },
}

const ILLUSTRATION = {
  dark: {
    cabinetTop: '#30333B',
    cabinetBottom: '#1B1D23',
    cone: '#0E0F12',
    dust: '#2A2D34',
    phoneTop: '#4A4E58',
    phoneBottom: '#2C2F36',
    knobTop: '#3D3D3D',
    knobBottom: '#1D1D1D',
  },
  light: {
    cabinetTop: '#EEF0F4',
    cabinetBottom: '#D3D7DE',
    cone: '#9AA0AA',
    dust: '#B7BCC4',
    phoneTop: '#2B2E35',
    phoneBottom: '#15171B',
    knobTop: '#FFFFFF',
    knobBottom: '#E9E9E9',
  },
} as const

const fontSans = Platform.select({
  ios: 'System',
  android: 'sans-serif',
  default: 'System',
}) as string
const fontMono = Platform.select({
  ios: 'Menlo',
  android: 'monospace',
  default: 'monospace',
}) as string

export function makeTheme(mode: ThemeMode, accentName: AccentName = DEFAULT_ACCENT): Theme {
  const b = BASE[mode]
  const dark = mode === 'dark'
  const [accent, accent2, onAccent] = ACCENTS[accentName][mode]
  const accentHi = mixHex(accent, '#FFFFFF', dark ? 0.16 : 0.1)
  const rim = (k: number) =>
    [
      alpha('#FFFFFF', Math.min(1, b.edgeTop * k)),
      alpha('#FFFFFF', Math.min(1, ((b.edgeTop + b.edgeBot) / 2) * k)),
      alpha('#FFFFFF', Math.min(1, b.edgeBot * k)),
    ] as const
  const spec = (k: number) => `inset 0px 1px 0px ${rgba('#FFFFFF', Math.min(1, b.hi * k))}`
  // Light mode adds a 1 px outline from elevation 2 so glass reads on pale backdrops.
  const outline = dark ? '' : `, 0px 0px 0px 1px ${rgba(b.shadow, 0.07)}`
  const lift = (level: 1 | 2 | 3) =>
    shadows(ELEVATION[level], b.shadow, b.shadowA) + (level >= 2 ? outline : '')
  const glow = (a: number, r: number, y = 0, color = accent) =>
    `0px ${y}px ${r}px ${rgba(color, a * b.glowK)}`

  return {
    mode,
    accentName,
    color: {
      base: b.base,
      ink: b.ink,
      inkSecondary: b.ink2,
      inkTertiary: b.ink3,
      accent,
      accent2,
      accentHi,
      accentInk: dark ? accentHi : accent,
      onAccent,
      live: b.live,
      warning: b.warning,
      danger: b.danger,
      hairline: alpha(b.ink, dark ? 0.1 : 0.08),
      border: alpha(b.ink, dark ? 0.16 : 0.12),
      borderStrong: alpha(b.ink, dark ? 0.42 : 0.52),
      track: alpha(b.track, b.trackA),
      grid: alpha(b.ink, 0.08),
      axis: alpha(b.ink, 0.22),
      scrim: alpha('#000000', dark ? 0.5 : 0.28),
      shadow: b.shadow,
      highlight: '#FFFFFF',
      onSignal: '#FFFFFF',
    },
    signal: { live: b.good, warning: b.warn, danger: b.bad },
    illustration: ILLUSTRATION[mode],
    glass: {
      backdrop: [
        `radial-gradient(ellipse 120% 45% at 50% 0%, ${alpha(dark ? accent : '#FFFFFF', dark ? 0.14 : 0.9)}, ${alpha(dark ? accent : '#FFFFFF', 0)})`,
        vgrad(b.backdropTop, b.backdropBottom),
      ].join(', '),
      card: {
        color: 'transparent',
        fill: vgrad(alpha('#FFFFFF', b.cardTop), alpha('#FFFFFF', b.cardBot)),
        rim: rim(0.8),
        shadow: `${lift(2)}, ${spec(0.8)}`,
      },
      control: {
        color: 'transparent',
        fill: vgrad(alpha('#FFFFFF', b.ctrlTop), alpha('#FFFFFF', b.ctrlBot)),
        rim: rim(0.9),
        shadow: `${lift(1)}, ${spec(0.8)}`,
      },
      bar: {
        color: b.barBot,
        fill: vgrad(b.barTop, b.barBot),
        rim: rim(1),
        shadow: `${lift(3)}, ${spec(1)}`,
      },
      well: {
        color: alpha('#000000', dark ? 0.28 : 0.06),
        shadow: `inset 0px 1px 2px ${rgba('#000000', dark ? 0.4 : 0.1)}`,
      },
      accentFill: vgrad(accentHi, accent),
      accentShadow: `${glow(0.5, 14, 5)}, 0px 1px 2px ${rgba(b.shadow, 0.25 * b.shadowA)}, inset 0px 1px 0px ${rgba('#FFFFFF', 0.35)}`,
      thumb: vgrad('#FFFFFF', '#EEEEEE'),
      // A white knob vanishes on the white track of a switch that is on.
      thumbOn:
        dark && accentName === 'Graphite'
          ? vgrad('#3A3A3A', '#1C1C1C')
          : vgrad('#FFFFFF', '#EEEEEE'),
      thumbShadow: `0px 2px 5px ${rgba('#000000', 0.3)}, 0px 0px 1px ${rgba('#000000', 0.12)}`,
    },
    tint: b.tint,
    glowK: b.glowK,
    radius: { tile: 16, field: 12, card: 22, sheet: 28, full: 9999 },
    font: { sans: fontSans, mono: fontMono },
    type: {
      display: 30,
      title: 22,
      section: 17,
      body: 14,
      label: 15,
      meta: 12,
      eyebrow: 11,
      data: 17,
    },
    space: (n: number) => n * 4,
  }
}

const lightTheme = makeTheme('light')
const darkTheme = makeTheme('dark')

export const themes: Record<ThemeMode, Theme> = {
  light: lightTheme,
  dark: darkTheme,
}

/** App icon artwork: fixed in every theme and accent. */
export const BRAND = {
  tileTop: '#08090B',
  tileBottom: '#121418',
  glow: '#38BDF8',
  tileRim: '#FFFFFF',
  sine: '#F1F5FB',
} as const

/** Camera scanner overlay: drawn over live video, so fixed in every theme. */
export const CAMERA = {
  backdrop: '#0B0B0B',
  corner: '#FFFFFF',
  cancelFill: 'linear-gradient(180deg, #3B3B3BE6, #1D1D1DE6)',
  cancelBorderTop: '#FFFFFF66',
  cancelBorderSide: '#FFFFFF33',
  cancelBorderBottom: '#FFFFFF14',
  cancelShadow: '0px 6px 18px rgba(0, 0, 0, 0.45)',
  cancelLabel: '#FFFFFF',
} as const

/** Printed QR code on its white paper: fixed so the code scans in both modes. */
export const QR_CODE = {
  paper: '#FFFFFF',
  ink: '#171717',
} as const

/** Position thumb on a track: white in both modes so it stays visible on the track. */
export const TRACK_THUMB = {
  fill: '#FFFFFF',
  border: 'rgba(0, 0, 0, 0.1)',
  shadow: '0px 2px 6px rgba(0, 0, 0, 0.35), 0px 0px 1px rgba(0, 0, 0, 0.15)',
} as const
