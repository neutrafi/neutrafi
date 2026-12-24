import { act } from 'react'
import { AccessibilityInfo } from 'react-native'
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
  notice: null as string | null,
  pairAgain: false,
  clearNotice: jest.fn(),
  setVolume: jest.fn(),
  setMute: jest.fn(),
  setNeutrafi: jest.fn(),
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
  neutrafiEnabled: true,
  bypassed: false,
  plays: 'Room',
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
    notice: null,
    pairAgain: false,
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

  it('does not ask a paired phone to pair while its first connection opens', () => {
    Object.assign(mockApp, { phase: 'connecting', connection: 'connecting' })
    const root = mount()
    expect(text(root)).toContain('Connecting to your desktop…')
    expect(text(root)).toContain('This phone is paired with Studio desktop.')
    expect(text(root)).not.toContain('Pair a desktop')
    expect(text(root)).not.toContain('cannot reach')
  })

  it('offers Pair again when the desktop has another certificate', () => {
    const reason = 'The desktop does not match the saved pairing certificate.'
    Object.assign(mockApp, { phase: 'ready', pairAgain: true, notice: reason })
    for (const snapshot of [null, CONNECTED]) {
      mockApp.snapshot = snapshot
      const root = mount()
      expect(text(root)).toContain(reason)
      fire(root, 'Pair again')
      act(() => root.unmount())
    }
    expect(mockApp.openPair).toHaveBeenCalledTimes(2)
  })

  it('says once that the desktop is offline, not at every try', () => {
    const say = jest
      .spyOn(AccessibilityInfo, 'announceForAccessibility')
      .mockImplementation(() => undefined)
    Object.assign(mockApp, { phase: 'ready', snapshot: CONNECTED, retryAt: Date.now() + 1_000 })
    const root = mount()
    for (let retry = 1; retry <= 3; retry += 1) {
      Object.assign(mockApp, { connection: 'connecting', retryAt: null })
      act(() => root.render(screen()))
      Object.assign(mockApp, { connection: 'offline', retryAt: Date.now() + retry * 20_000 })
      act(() => root.render(screen()))
    }
    expect(say.mock.calls).toEqual([['Desktop offline.']])
    // Android reads a live region again whenever its text changes.
    const spoken = nodes(root).filter((node) => node.props.accessibilityLiveRegion === 'polite')
    expect(spoken.map((node) => node.children.join(''))).toEqual([
      'Showing the last state from Studio desktop. Controls are off until it reconnects.',
    ])
    act(() => root.unmount())
    say.mockRestore()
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
    expect(byLabel('Neutrafi')?.props.accessibilityState).toMatchObject({ disabled: true })
    expect(byLabel('Output USB DAC. Change output.')?.props.accessibilityState).toMatchObject({
      disabled: true,
    })

    fire(root, 'Hold to bypass Neutrafi', 'onPressIn')
    fire(root, 'Hold to bypass Neutrafi', 'onPressOut')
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

    fire(root, 'Hold to bypass Neutrafi', 'onPressIn')
    expect(mockApp.bypassHold).toHaveBeenCalledTimes(1)
    fire(root, 'Hold to bypass Neutrafi', 'onPressOut')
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

  it('says what Neutrafi does to the sound now', () => {
    mockApp.phase = 'ready'
    mockApp.connection = 'connected'
    const shown = (state: Partial<State>) => {
      mockApp.snapshot = { ...CONNECTED, ...state }
      const root = mount()
      const all = text(root)
      act(() => root.unmount())
      return all
    }
    expect(shown({ processing: false })).toContain('Not running')
    expect(shown({ processing: false })).not.toContain('On · ')
    expect(shown({ processing: true })).toContain('On · Room')
    expect(shown({ bypassed: true, plays: 'EQ only' })).toContain('Bypassed · EQ only')
    const off = { neutrafiEnabled: false, plays: 'Original sound' }
    expect(shown(off)).toContain('Off · Original sound')
  })

  it('gives the reason the desktop names when the sound cannot be corrected', () => {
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
    const setUp = 'Neutrafi is not set up on Speakers.'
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
    expect(faulted).not.toContain('On · ')

    const ready = 'Ready. Neutrafi starts with the next sound.'
    const waiting = shown({ processing: true, effectState: 'ready', effectMessage: ready })
    expect(waiting).toContain('On · Room')
    expect(waiting).toContain(ready)

    const idle = 'System audio is not running.'
    const stopped = shown({ processing: false, effectState: 'stopped', effectMessage: idle })
    expect(stopped).toContain('Not running · press Start on the desktop')
    expect(stopped).not.toContain(idle)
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
    fire(root, 'Hold to bypass Neutrafi', 'onPressIn')
    show(true)
    jest.advanceTimersByTime(700)
    fire(root, 'Hold to bypass Neutrafi', 'onPressOut')
    expect(mockApp.bypassRelease).not.toHaveBeenCalled()
    show(false)

    fire(root, 'Hold to bypass Neutrafi', 'onPressIn')
    expect(mockApp.bypassHold).toHaveBeenCalledTimes(2)
    jest.useRealTimers()
    act(() => root.unmount())
  })

  it('lets a screen reader end a bypass the desktop started', () => {
    mockApp.phase = 'ready'
    mockApp.connection = 'connected'
    mockApp.snapshot = { ...CONNECTED, bypassed: true }
    const root = mount()
    fire(root, 'Hold to bypass Neutrafi', 'onAccessibilityAction')
    expect(mockApp.bypassRelease).toHaveBeenCalledTimes(1)
    expect(mockApp.bypassHold).not.toHaveBeenCalled()
    act(() => root.unmount())
  })
})
