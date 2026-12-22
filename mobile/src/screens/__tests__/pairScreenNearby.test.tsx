import { act } from 'react'
import { createRoot, type TestInstance } from 'test-renderer'
import * as SecureStore from 'expo-secure-store'

import { browseDesktops } from '../../protocol/native'
import type { RemoteSession } from '../../protocol/session'
import { AppStateProvider } from '../../state/AppState'
import { PairScreen } from '../PairScreen'

jest.mock('expo-secure-store', () => {
  const data = new Map<string, string>()
  return {
    __data: data,
    getItemAsync: jest.fn(async (key: string) => data.get(key) ?? null),
    setItemAsync: jest.fn(async (key: string, value: string) => {
      data.set(key, value)
    }),
    deleteItemAsync: jest.fn(async (key: string) => {
      data.delete(key)
    }),
  }
})

jest.mock('../../protocol/native', () => ({
  ...jest.requireActual('../../protocol/native'),
  browseDesktops: jest.fn(),
}))

jest.mock('../../config', () => ({
  REAL_TRANSPORT_AVAILABLE: true,
  TRANSPORT_MODE: 'pinned',
}))

jest.mock('expo-camera', () => ({
  CameraView: () => null,
  useCameraPermissions: jest.fn(() => [null, jest.fn()]),
}))

;(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true

const PIN = `sha256:${'9f'.repeat(32)}`
const browse = browseDesktops as jest.MockedFunction<typeof browseDesktops>

type Node = Exclude<TestInstance['children'][number], string>

async function settle(): Promise<void> {
  for (let index = 0; index < 12; index += 1) {
    await act(async () => {
      await Promise.resolve()
    })
  }
}

function flatten(node: TestInstance, out: Node[]): void {
  for (const child of node.children) {
    if (typeof child === 'string') continue
    out.push(child)
    flatten(child, out)
  }
}

function pressNode(node: Node): void {
  let fiber = node.unstable_fiber
  while (fiber) {
    const props = fiber.memoizedProps as { onPress?: () => void } | undefined
    if (props && typeof props.onPress === 'function') {
      act(() => {
        props.onPress?.()
      })
      return
    }
    fiber = fiber.return
  }
  throw new Error(`no press handler for ${node.type}`)
}

function sessionThatFails(): RemoteSession {
  return {
    mode: 'network',
    onMessage: () => () => undefined,
    onClose: () => () => undefined,
    connect: jest.fn(async () => {
      throw new Error('Could not connect.')
    }),
    disconnect: () => undefined,
    forget: async () => undefined,
    send: () => undefined,
    sendPhoneLog: async () => undefined,
    requestCapture: () => undefined,
    nextPoint: () => undefined,
    redoPoint: () => undefined,
    endSurvey: () => undefined,
    onMicStreamFailed: () => () => undefined,
    interruptMicStream: () => false,
  } as unknown as RemoteSession
}

function mountPair(session: RemoteSession) {
  const root = createRoot()
  act(() => {
    root.render(
      <AppStateProvider session={session}>
        <PairScreen />
      </AppStateProvider>,
    )
  })
  const nodes = (): Node[] => {
    const out: Node[] = []
    flatten(root.container, out)
    return out
  }
  const textShown = (text: string) => nodes().some((node) => node.props.children === text)
  const byLabel = (label: string) => nodes().find((node) => node.props.accessibilityLabel === label)
  const typeCode = (value: string) => {
    const codeInput = nodes().find(
      (node) =>
        node.props.accessibilityLabel === 'Six-digit pairing code' &&
        typeof node.props.onChangeText === 'function',
    )
    act(() => {
      ;(codeInput!.props.onChangeText as (next: string) => void)(value)
    })
  }
  const pressConnect = () => {
    pressNode(nodes().find((node) => node.props.testID === 'pair-connect')!)
  }
  return { root, nodes, textShown, byLabel, typeCode, pressConnect }
}

describe('PairScreen desktops on this network', () => {
  beforeEach(() => {
    ;(SecureStore as unknown as { __data: Map<string, string> }).__data.clear()
    jest.clearAllMocks()
  })

  test('lists desktops and choosing one carries its address and pin into pairing', async () => {
    browse.mockResolvedValue([
      {
        name: 'studio-mac',
        host: '192.168.1.24',
        port: 47931,
        txt: { v: '1', name: 'Studio Mac', pair: '1', fp: PIN },
      },
    ])
    const session = sessionThatFails()
    const { root, textShown, byLabel, typeCode, pressConnect } = mountPair(session)
    await settle()

    expect(textShown('Desktops on this network')).toBe(true)
    const choice = byLabel('Studio Mac, pairing open')
    expect(choice).toBeDefined()
    pressNode(choice!)
    typeCode('428137')
    pressConnect()
    await settle()

    expect(session.connect).toHaveBeenCalledWith(
      expect.objectContaining({
        host: '192.168.1.24',
        port: 47931,
        fingerprint: PIN,
        code: '428137',
      }),
    )
    act(() => root.unmount())
  })

  test('shows one plain line and keeps manual entry when nothing is found', async () => {
    browse.mockResolvedValue([])
    const { root, textShown, nodes } = mountPair(sessionThatFails())
    await settle()

    expect(textShown('No desktops found on this network. Enter the address manually below.')).toBe(
      true,
    )
    expect(
      nodes().some((node) => node.props.children === 'Desktop not found? Enter it manually'),
    ).toBe(true)
    act(() => root.unmount())
  })

  test('shows the Local Network line with Open Settings when iOS refuses access', async () => {
    browse.mockRejectedValue(Object.assign(new Error('denied'), { code: 'local_network_denied' }))
    const { root, textShown, nodes } = mountPair(sessionThatFails())
    await settle()

    expect(
      textShown(
        'Local Network access is off for Neutrafi Remote. Turn it on in Settings, then search again. You can enter the address manually below.',
      ),
    ).toBe(true)
    expect(nodes().some((node) => node.props.children === 'Open Settings')).toBe(true)
    expect(
      nodes().some((node) => node.props.children === 'Desktop not found? Enter it manually'),
    ).toBe(true)
    act(() => root.unmount())
  })
})
