/**
 * Daylight Studio mobile tokens.
 *
 * Values are reused from `design/system/tokens.json` (dirB, light + dark).
 * The companion app owns its implementation and does not link GPL code; see
 * `NOTICE`. Sizes follow the 390 × 844 design reference and the 44 pt minimum
 * touch target from `the interface spec` §9.
 */
import { Platform } from 'react-native';

export type ThemeMode = 'light' | 'dark';

export interface Theme {
  mode: ThemeMode;
  color: {
    base: string;
    raised: string;
    sunken: string;
    overlay: string;
    inverse: string;
    borderSubtle: string;
    border: string;
    borderStrong: string;
    ink: string;
    inkSecondary: string;
    inkTertiary: string;
    onAction: string;
    accent: string;
    accentPressed: string;
    accentSubtle: string;
    selection: string;
    live: string;
    liveSurface: string;
    warning: string;
    warningSurface: string;
    danger: string;
    dangerSurface: string;
    measuring: string;
    measuringSurface: string;
    focus: string;
    track: string;
    chartMeasured: string;
    chartTarget: string;
    chartCorrected: string;
    chartGrid: string;
    chartAxis: string;
  };
  radius: {
    chip: number;
    control: number;
    panel: number;
    card: number;
    dialog: number;
    full: number;
  };
  font: {
    sans: string;
    mono: string;
  };
  type: {
    display: number;
    title: number;
    section: number;
    body: number;
    bodySmall: number;
    label: number;
    meta: number;
    micro: number;
    overline: number;
    data: number;
    dataLarge: number;
  };
  space: (n: number) => number;
}

const fontSans = Platform.select({
  ios: 'System',
  android: 'sans-serif',
  default: 'System',
}) as string;
const fontMono = Platform.select({
  ios: 'Menlo',
  android: 'monospace',
  default: 'monospace',
}) as string;

const base = {
  radius: { chip: 6, control: 8, panel: 12, card: 14, dialog: 18, full: 9999 },
  font: { sans: fontSans, mono: fontMono },
  type: {
    display: 30,
    title: 22,
    section: 17,
    body: 13,
    bodySmall: 12,
    label: 13,
    meta: 10,
    micro: 9,
    overline: 8,
    data: 12,
    dataLarge: 20,
  },
  space: (n: number) => n * 4,
};

export const lightTheme: Theme = {
  ...base,
  mode: 'light',
  color: {
    base: '#F7F7F5',
    raised: '#FFFFFF',
    sunken: '#EFEFEC',
    overlay: '#FFFFFF',
    inverse: '#1B1D1B',
    borderSubtle: '#ECECE8',
    border: '#DFDFD9',
    borderStrong: '#8E8E86',
    ink: '#1B1D1B',
    inkSecondary: '#5C605A',
    inkTertiary: '#6F736C',
    onAction: '#FFFFFF',
    accent: '#1E5AC8',
    accentPressed: '#123A88',
    accentSubtle: '#DCE7FF',
    selection: '#DCE7FF',
    live: '#0E7C5A',
    liveSurface: '#E6F4EE',
    warning: '#8A5A00',
    warningSurface: '#FBF0DA',
    danger: '#B42318',
    dangerSurface: '#FAE7E4',
    measuring: '#0E6E86',
    measuringSurface: '#E4F2F5',
    focus: '#1E5AC8',
    track: '#E6E7E3',
    chartMeasured: '#5A6270',
    chartTarget: '#161815',
    chartCorrected: '#1D4ED8',
    chartGrid: '#EDEEE9',
    chartAxis: '#D2D3CC',
  },
};

export const darkTheme: Theme = {
  ...base,
  mode: 'dark',
  color: {
    base: '#121413',
    raised: '#191C1A',
    sunken: '#0D0F0E',
    overlay: '#1E2220',
    inverse: '#F1F2EE',
    borderSubtle: '#242824',
    border: '#2C302D',
    borderStrong: '#626A61',
    ink: '#F1F2EE',
    inkSecondary: '#A6ABA2',
    inkTertiary: '#8A9087',
    onAction: '#0B1220',
    accent: '#8AB4FF',
    accentPressed: '#6C9BF5',
    accentSubtle: '#25324A',
    selection: '#25324A',
    live: '#4ADE9E',
    liveSurface: '#12281F',
    warning: '#F2C15C',
    warningSurface: '#2A2414',
    danger: '#FF8A80',
    dangerSurface: '#2B1614',
    measuring: '#67D4E8',
    measuringSurface: '#10262A',
    focus: '#8AB4FF',
    track: '#2A2F2B',
    chartMeasured: '#A3ACBD',
    chartTarget: '#F3F4F6',
    chartCorrected: '#8AB4FF',
    chartGrid: '#20241F',
    chartAxis: '#343A35',
  },
};

export const themes: Record<ThemeMode, Theme> = {
  light: lightTheme,
  dark: darkTheme,
};
