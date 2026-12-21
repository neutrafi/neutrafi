import { act } from 'react'
import { SafeAreaProvider } from 'react-native-safe-area-context'
import { createRoot, type TestInstance } from 'test-renderer'

import { CalibrateScreen } from '../CalibrateScreen'

type Node = Exclude<TestInstance['children'][number], string>

const mockApp = {
  phase: 'ready',
  mode: 'network',
  connection: 'connected',
  snapshot: { volume: 0.5, mute: false, correctionEnabled: true, bypassed: false, profiles: [], headroomDb: 0 },
  resume: null,
  surveyView: 'ended',
  guidance: null,
  remoteView: null,
  captureRequest: null,
  captureResult: null,
  captureProgress: 0,
  resumeText: null,
  joinSurvey: jest.fn(),
  beginCapture: jest.fn(),
  cancelCapture: jest.fn(),
  nextPoint: jest.fn(),
  redoPoint: jest.fn(),
  leaveSurvey: jest.fn(),
  dismissSurvey: jest.fn(),
  setTab: jest.fn(),
  openPair: jest.fn(),
  reconnect: jest.fn(async () => undefined),
  notice: null,
  clearNotice: jest.fn(),
  micBlocked: false,
  retryAt: null as number | null,
  capabilities: [] as string[],
  profiles: [] as unknown[],
  desktopName: 'Studio desktop',
  setVolume: jest.fn(),
  setMute: jest.fn(),
  setCorrection: jest.fn(),
  bypassHold: jest.fn(),
  bypassRelease: jest.fn(),
  switchProfile: jest.fn(),
  switchOutput: jest.fn(),
  sendPhoneAction: jest.fn(),
  clearRemote: jest.fn(),
  dismissSurveyNotice: jest.fn(),
  sendPhoneLog: jest.fn(),
  forget: jest.fn(),
  clearSurveyNotice: jest.fn(),
  openSettings: jest.fn(),
  micReading: null,
  refreshMic: jest.fn(),
  setMicBlocked: jest.fn(),
  setSurveyView: jest.fn(),
  setRemoteView: jest.fn(),
  setCaptureResult: jest.fn(),
  setCaptureProgress: jest.fn(),
  setResume: jest.fn(),
  setNotice: jest.fn(),
  discover: jest.fn(),
  nearby: [],
  searchNearby: jest.fn(),
  pairing: false,
  closePair: jest.fn(),
  pair: jest.fn(),
  pairingError: null,
}

jest.mock('../../state/AppState', () => ({
  useApp: () => mockApp,
}))
jest.mock('../../state/foreground', () => ({
  onAppForeground: () => () => undefined,
  onAppBackground: () => () => undefined,
}))
jest.mock('../micPermission', () => ({
  readMicPermission: jest.fn(async () => ({ status: 'granted' })),
  micPermissionLabel: () => ({ value: 'Allowed', allowed: true }),
}))

;(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true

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

function press(root: ReturnType<typeof createRoot>, label: string): void {
  const nodes: Node[] = []
  const walk = (node: TestInstance) => {
    for (const child of node.children) {
      if (typeof child === 'string') continue
      nodes.push(child)
      walk(child)
    }
  }
  walk(root.container)
  const target = nodes.find((node) => node.props.accessibilityLabel === label)
  expect(target).toBeDefined()
  let fiber = target!.unstable_fiber
  while (fiber) {
    const handler = (fiber.memoizedProps as { onPress?: () => void } | undefined)?.onPress
    if (typeof handler === 'function') {
      act(() => {
        handler()
      })
      return
    }
    fiber = fiber.return
  }
}

function mount() {
  const root = createRoot()
  act(() => {
    root.render(
      <SafeAreaProvider
        initialMetrics={{
          frame: { x: 0, y: 0, width: 390, height: 844 },
          insets: { top: 0, left: 0, right: 0, bottom: 0 },
        }}
      >
        <CalibrateScreen />
      </SafeAreaProvider>,
    )
  })
  return root
}

beforeEach(() => {
  jest.clearAllMocks()
  mockApp.surveyView = 'ended'
  mockApp.connection = 'connected'
  mockApp.snapshot = {
    volume: 0.5,
    mute: false,
    correctionEnabled: true,
    bypassed: false,
    profiles: [],
    headroomDb: 0,
  } as never
})

describe('CalibrateScreen', () => {
  it('shows the short end state when the measurement ends on the desktop', async () => {
    const root = mount()
    await act(async () => {
      await Promise.resolve()
    })
    expect(text(root)).toContain('The measurement ended on the desktop.')
    press(root, 'Done')
    expect(mockApp.dismissSurvey).toHaveBeenCalledTimes(1)
    act(() => root.unmount())
  })
})
