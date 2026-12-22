import { act } from 'react'
import { SafeAreaProvider } from 'react-native-safe-area-context'
import { createRoot, type TestInstance } from 'test-renderer'

import type { State } from '../../protocol/types'
import { HomeScreen } from '../HomeScreen'

type Node = Exclude<TestInstance['children'][number], string>

const mockApp = {
  phase: 'pairing',
  mode: 'network',
  snapshot: null as State | null,
  capabilities: ['switch_output'],
  connection: 'offline',
  desktopName: 'Studio desktop',
  activeProfile: null as { id: string; name: string; kind?: string } | null,
  profiles: [] as Array<{ id: string; name: string; kind: string; correctionEnabled: boolean }>,
  notice: null,
  clearNotice: jest.fn(),
  setVolume: jest.fn(),
  setMute: jest.fn(),
  setCorrection: jest.fn(),
  bypassHold: jest.fn(),
  bypassRelease: jest.fn(),
  switchProfile: jest.fn(),
  switchOutput: jest.fn(),
  openPair: jest.fn(),
  reconnect: jest.fn(async () => undefined),
  retryAt: null as number | null,
  setTab: jest.fn(),
}

jest.mock('../../state/AppState', () => ({ useApp: () => mockApp }))

;(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true

const CONNECTED: State = {
  seq: 1,
  volume: 0.5,
  mute: false,
  correctionEnabled: true,
  bypassed: false,
  activeProfileId: 'room',
  profiles: [],
  output: { deviceId: 'dac', name: 'USB DAC', sampleRateHz: 48_000, channels: 2 },
  outputs: [
    { deviceId: 'dac', name: 'USB DAC', sampleRateHz: 48_000, channels: 2 },
    { deviceId: 'spk', name: 'Speakers', sampleRateHz: 44_100, channels: 2 },
  ],
  headroomDb: -6,
}

function nodes(root: ReturnType<typeof createRoot>): Node[] {
  const out: Node[] = []
  const walk = (node: TestInstance) => {
    for (const child of node.children) {
      if (typeof child === 'string') continue
      out.push(child)
      walk(child)
    }
  }
  walk(root.container)
  return out
}

function text(root: ReturnType<typeof createRoot>): string {
  const parts: string[] = []
  const walk = (node: TestInstance) => {
    for (const child of node.children) {
      if (typeof child === 'string') parts.push(child)
      else walk(child)
    }
  }
  walk(root.container)
  return parts.join('')
}

/** Calls the nearest handler named `event` on the node with this label or text. */
function fire(root: ReturnType<typeof createRoot>, match: string, event = 'onPress'): void {
  const target = nodes(root).find(
    (node) =>
      node.props.accessibilityLabel === match ||
      node.children.some((child) => typeof child === 'string' && child === match),
  )
  if (!target) throw new Error(`no node for ${match}`)
  let fiber = target.unstable_fiber
  while (fiber) {
    const handler = (fiber.memoizedProps as Record<string, unknown> | undefined)?.[event]
    if (typeof handler === 'function') {
      act(() => {
        ;(handler as () => void)()
      })
      return
    }
    fiber = fiber.return
  }
  throw new Error(`no ${event} for ${match}`)
}

const screen = () => (
  <SafeAreaProvider
    initialMetrics={{
      frame: { x: 0, y: 0, width: 390, height: 844 },
      insets: { top: 0, left: 0, right: 0, bottom: 0 },
    }}
  >
    <HomeScreen />
  </SafeAreaProvider>
)

function mount() {
  const root = createRoot()
  act(() => root.render(screen()))
  return root
}

beforeEach(() => {
  jest.clearAllMocks()
  Object.assign(mockApp, {
    phase: 'pairing',
    mode: 'network',
    snapshot: null,
    connection: 'offline',
    activeProfile: null,
    profiles: [],
    retryAt: null,
  })
})

describe('HomeScreen', () => {
  it('asks an unpaired phone to pair a desktop', () => {
    const root = mount()
    expect(text(root)).toContain('No desktop connected')
    fire(root, 'Pair a desktop')
    expect(mockApp.openPair).toHaveBeenCalledTimes(1)
  })

  it('offers Reconnect and the next try time when the paired desktop is offline', () => {
    mockApp.phase = 'ready'
    mockApp.retryAt = Date.now() + 30_000
    const root = mount()
    expect(text(root)).toContain('Desktop offline')
    expect(text(root)).toContain('This phone is paired with Studio desktop')
    expect(text(root)).toContain('Reconnecting… next try at')
    fire(root, 'Reconnect')
    expect(mockApp.reconnect).toHaveBeenCalledTimes(1)
  })

  it('says it is connecting while the first connection opens', () => {
    mockApp.connection = 'connecting'
    const root = mount()
    expect(text(root)).toContain('Connecting to your desktop…')
    expect(text(root)).toContain('Connecting')
  })

  it('offers Reconnect after a drop keeps the last desktop snapshot', () => {
    mockApp.phase = 'ready'
    mockApp.connection = 'offline'
    mockApp.snapshot = CONNECTED
    mockApp.retryAt = Date.now() + 30_000
    const root = mount()

    const reconnect = nodes(root).find(
      (node) =>
        node.props.accessibilityLabel === 'Reconnect' ||
        node.children.some((child) => child === 'Reconnect'),
    )
    expect(reconnect).toBeDefined()
    expect(text(root)).toContain('Showing the last state from Studio desktop')
    expect(text(root)).toContain('Reconnecting… next try at')
    expect(text(root)).toContain('Desktop offline')
    const byLabel = (label: string) =>
      nodes(root).find((node) => node.props.accessibilityLabel === label)
    expect(byLabel('Mute')?.props.accessibilityState).toMatchObject({ disabled: true })
    expect(byLabel('Volume')?.props.accessibilityState).toMatchObject({ disabled: true })
    expect(byLabel('Correction')?.props.accessibilityState).toMatchObject({ disabled: true })
    expect(byLabel('Output USB DAC. Change output.')?.props.accessibilityState).toMatchObject({
      disabled: true,
    })

    fire(root, 'Hold to bypass correction', 'onPressIn')
    fire(root, 'Hold to bypass correction', 'onPressOut')
    expect(mockApp.bypassHold).not.toHaveBeenCalled()
    expect(mockApp.bypassRelease).not.toHaveBeenCalled()

    fire(root, 'Reconnect')
    expect(mockApp.reconnect).toHaveBeenCalledTimes(1)
  })

  it('closes an open picker when the desktop drops', () => {
    mockApp.phase = 'ready'
    mockApp.connection = 'connected'
    mockApp.snapshot = CONNECTED
    const root = mount()
    fire(root, 'Output USB DAC. Change output.')
    expect(text(root)).toContain('Speakers')

    mockApp.connection = 'offline'
    mockApp.retryAt = Date.now() + 5_000
    act(() => root.render(screen()))
    expect(text(root)).not.toContain('Use Speakers')
    expect(text(root)).toContain('Desktop offline')
  })

  it('shows the desktop state and sends mute, bypass and tab changes', () => {
    mockApp.phase = 'ready'
    mockApp.connection = 'connected'
    mockApp.snapshot = CONNECTED
    mockApp.activeProfile = { id: 'room', name: 'Living room' }
    mockApp.profiles = [
      { id: 'room', name: 'Living room', kind: 'speaker', correctionEnabled: true },
    ]
    const root = mount()
    expect(text(root)).toContain('Studio desktop · USB DAC · 48 kHz')

    fire(root, 'Mute')
    expect(mockApp.setMute).toHaveBeenCalledWith(true)

    fire(root, 'Hold to bypass correction', 'onPressIn')
    expect(mockApp.bypassHold).toHaveBeenCalledTimes(1)
    fire(root, 'Hold to bypass correction', 'onPressOut')
    expect(mockApp.bypassRelease).toHaveBeenCalledTimes(1)

    fire(root, 'Open')
    expect(mockApp.setTab).toHaveBeenCalledWith('calibrate')
  })

  it('names the demo desktop as Demo desktop', () => {
    mockApp.mode = 'mock'
    mockApp.connection = 'connected'
    mockApp.snapshot = CONNECTED
    const root = mount()
    expect(text(root)).toContain('Demo desktop · USB DAC')
  })

  it('opens the output picker with each output and its rate', () => {
    mockApp.connection = 'connected'
    mockApp.snapshot = CONNECTED
    const root = mount()
    fire(root, 'Output USB DAC. Change output.')
    expect(text(root)).toContain('Speakers')
    expect(text(root)).toContain('44.1 kHz')
  })

  it('says what Correction does to the sound now', () => {
    mockApp.phase = 'ready'
    mockApp.connection = 'connected'
    const shown = (state: Partial<State>, kind?: string) => {
      mockApp.snapshot = { ...CONNECTED, ...state }
      mockApp.activeProfile = kind ? { id: 'room', name: 'Room', kind } : null
      const root = mount()
      const all = text(root)
      act(() => root.unmount())
      return all
    }
    expect(shown({ processing: false }, 'speaker')).toContain('Not running')
    expect(shown({ processing: false }, 'speaker')).not.toContain('Correction on ')
    expect(shown({ processing: true }, 'speaker')).toContain('Correction on · speaker & room')
    expect(shown({}, 'headphone')).toContain('Correction on · headphone')
    expect(shown({ processing: true })).not.toContain('Correction on · speaker & room')
    expect(shown({ bypassed: true }, 'speaker')).toContain('Bypassed · original sound')
    expect(shown({ correctionEnabled: false }, 'speaker')).toContain(
      'Correction off · original sound',
    )
  })

  it('gives the reason the desktop names when Correction cannot run', () => {
    mockApp.phase = 'ready'
    mockApp.connection = 'connected'
    mockApp.activeProfile = { id: 'room', name: 'Room', kind: 'speaker' }
    const shown = (state: Partial<State>) => {
      mockApp.snapshot = { ...CONNECTED, ...state }
      const root = mount()
      const all = text(root)
      act(() => root.unmount())
      return all
    }
    const setUp = 'Correction is not set up on Speakers.'
    const blocked = shown({
      processing: false,
      effectState: 'not_set_up',
      effectMessage: setUp,
    })
    expect(blocked.split(setUp)).toHaveLength(2)
    expect(blocked).not.toContain('press Start')

    const missing = 'Windows has not loaded the effect on this output.'
    const faulted = shown({
      processing: true,
      effectState: 'not_loaded',
      effectMessage: missing,
    })
    expect(faulted.split(missing)).toHaveLength(2)
    expect(faulted).not.toContain('Correction on ')

    const ready = 'Ready. Correction starts with the next sound.'
    const waiting = shown({ processing: true, effectState: 'ready', effectMessage: ready })
    expect(waiting).toContain('Correction on · speaker & room')
    expect(waiting).toContain(ready)

    const preview = 'Preview only — start system audio to apply EQ to playback.'
    const stopped = shown({ processing: false, effectState: 'stopped', effectMessage: preview })
    expect(stopped).toContain('Not running · press Start on the desktop')
    expect(stopped).not.toContain(preview)
  })

  it('starts a new bypass after the desktop ended a latched one', () => {
    jest.useFakeTimers()
    mockApp.phase = 'ready'
    mockApp.connection = 'connected'
    mockApp.snapshot = CONNECTED
    const root = mount()
    const show = (bypassed: boolean) => {
      mockApp.snapshot = { ...CONNECTED, bypassed }
      act(() => root.render(screen()))
    }
    fire(root, 'Hold to bypass correction', 'onPressIn')
    show(true)
    jest.advanceTimersByTime(700)
    fire(root, 'Hold to bypass correction', 'onPressOut')
    expect(mockApp.bypassRelease).not.toHaveBeenCalled()
    show(false)

    fire(root, 'Hold to bypass correction', 'onPressIn')
    expect(mockApp.bypassHold).toHaveBeenCalledTimes(2)
    jest.useRealTimers()
    act(() => root.unmount())
  })

  it('lets a screen reader end a bypass the desktop started', () => {
    mockApp.phase = 'ready'
    mockApp.connection = 'connected'
    mockApp.snapshot = { ...CONNECTED, bypassed: true }
    const root = mount()
    fire(root, 'Hold to bypass correction', 'onAccessibilityAction')
    expect(mockApp.bypassRelease).toHaveBeenCalledTimes(1)
    expect(mockApp.bypassHold).not.toHaveBeenCalled()
    act(() => root.unmount())
  })
})
