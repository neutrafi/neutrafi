import type { FramePlatform } from './platform'
import { resolvePreviewFrame } from './platform'
import type { TitleBarValue, WindowButtonsValue, WindowConfig } from './configTypes'

export type WindowButtonId = 'minimize' | 'maximize' | 'close'
export type WindowChromeFrame = FramePlatform | 'mac'

export interface WindowChromeState {
  title_bar: TitleBarValue
  policy: WindowButtonsValue
  left: WindowButtonId[]
  right: WindowButtonId[]
}

export const WINDOW_BUTTONS_RIGHT: ReadonlyArray<WindowButtonId> = ['minimize', 'maximize', 'close']
export const WINDOW_BUTTONS_LEFT: ReadonlyArray<WindowButtonId> = ['close', 'minimize', 'maximize']

function parseSide(side: string): WindowButtonId[] {
  const buttons: WindowButtonId[] = []
  for (const raw of side.split(',')) {
    const name = raw.trim()
    const button: WindowButtonId | null =
      name === 'minimize'
        ? 'minimize'
        : name === 'maximize'
          ? 'maximize'
          : name === 'close'
            ? 'close'
            : null
    if (button && !buttons.includes(button)) buttons.push(button)
  }
  return buttons
}

/**
 * Parse GTK's gtk-decoration-layout. No setting, which GTK reports as its
 * built-in "menu:close", means minimise, maximise, close on the right.
 */
export function parseGtkDecorationLayout(layout: string | null | undefined): {
  left: WindowButtonId[]
  right: WindowButtonId[]
} {
  if (layout === null || layout === undefined || layout === 'menu:close') {
    return { left: [], right: [...WINDOW_BUTTONS_RIGHT] }
  }
  const colon = layout.indexOf(':')
  if (colon < 0) return { left: [], right: [...WINDOW_BUTTONS_RIGHT] }
  return {
    left: parseSide(layout.slice(0, colon)),
    right: parseSide(layout.slice(colon + 1)),
  }
}

export function layoutFor(
  frame: WindowChromeFrame,
  policy: WindowButtonsValue,
  gtkLayout?: string | null,
): { left: WindowButtonId[]; right: WindowButtonId[] } {
  if (policy === 'left') return { left: [...WINDOW_BUTTONS_LEFT], right: [] }
  if (policy === 'right') return { left: [], right: [...WINDOW_BUTTONS_RIGHT] }
  if (frame === 'win') return { left: [], right: [...WINDOW_BUTTONS_RIGHT] }
  return parseGtkDecorationLayout(gtkLayout)
}

export function resolveFrameTarget(
  tauri: boolean,
  os: string | undefined,
  view: string | undefined,
  search: string,
): WindowChromeFrame | null {
  if (!tauri) return resolvePreviewFrame(search)
  if (view !== 'main') return null
  return os === 'win' || os === 'linux' || os === 'mac' ? os : null
}

function parsePolicy(value: string | null): WindowButtonsValue {
  const policy = (value ?? '').trim().toLowerCase()
  return policy === 'left' || policy === 'right' ? policy : 'auto'
}

/** Browser-preview frame state for `?frame=win|linux` (plus optional buttons/layout test parameters). */
export function previewChromeState(
  search: string,
  config?: Pick<WindowConfig, 'title_bar' | 'buttons'>,
): WindowChromeState | null {
  const frame = resolvePreviewFrame(search)
  if (!frame) return null
  const params = new URLSearchParams(search)
  const queryPolicy = params.get('buttons')
  const policy = queryPolicy ? parsePolicy(queryPolicy) : config ? config.buttons : 'auto'
  const gtkLayout = frame === 'linux' ? params.get('layout') : null
  if (config?.title_bar === 'system') {
    return { title_bar: 'system', policy, left: [], right: [] }
  }
  const { left, right } = layoutFor(frame, policy, gtkLayout)
  return { title_bar: 'neutrafi', policy, left, right }
}

/** Header insets from the sides and buttons actually used. */
export function headerInsets(
  frame: WindowChromeFrame,
  left: ReadonlyArray<WindowButtonId>,
  right: ReadonlyArray<WindowButtonId>,
): { left: number; right: number } {
  if (frame === 'mac') {
    // The header already has 20 px padding. Three traffic lights and the gap
    // or two take 76 px more; with no buttons on a side the free side stays.
    return {
      left: left.length > 0 ? 96 : 20,
      right: right.length > 0 ? 96 : 20,
    }
  }
  const reserve = (count: number, side: 'left' | 'right') => {
    if (count === 0) return side === 'left' ? 16 : 20
    if (frame === 'win') return count * 46 + 12
    const group = count * 24 + Math.max(0, count - 1) * 8
    return 16 + group + 46
  }
  return { left: reserve(left.length, 'left'), right: reserve(right.length, 'right') }
}

export function chromeStateForConfig(
  config: WindowConfig,
  frame: WindowChromeFrame,
  gtkLayout?: string | null,
): WindowChromeState {
  if (config.title_bar === 'system') {
    return { title_bar: 'system', policy: config.buttons, left: [], right: [] }
  }
  const { left, right } = layoutFor(frame, config.buttons, gtkLayout)
  return { title_bar: 'neutrafi', policy: config.buttons, left, right }
}

export function isWindowButton(value: unknown): value is WindowButtonId {
  return value === 'minimize' || value === 'maximize' || value === 'close'
}
