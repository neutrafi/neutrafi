import { act } from 'react'
import { createRoot, type TestInstance } from 'test-renderer'
import * as SecureStore from 'expo-secure-store'

import { RemoteProtocolError } from '../../protocol/client'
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

jest.mock('../../config', () => ({
  REAL_TRANSPORT_AVAILABLE: true,
  TRANSPORT_MODE: 'pinned',
}))

jest.mock('expo-camera', () => ({
  CameraView: () => null,
  useCameraPermissions: jest.fn(() => [null, jest.fn()]),
}))

;(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true

async function settle(turns = 12): Promise<void> {
  for (let index = 0; index < turns; index += 1) {
    await act(async () => {
      await Promise.resolve()
    })
  }
}

function flatten(
  node: TestInstance,
  out: Array<Exclude<TestInstance['children'][number], string>>,
): void {
  for (const child of node.children) {
    if (typeof child === 'string') continue
    out.push(child)
    flatten(child, out)
  }
}

function pressNode(node: Exclude<TestInstance['children'][number], string>): void {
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

function sessionThatFails(error: Error): RemoteSession {
  return {
    mode: 'network',
    onMessage: () => () => undefined,
    onClose: () => () => undefined,
    connect: jest.fn(async () => {
      throw error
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
  }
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
  const snapshot = () => {
    const nodes: Array<Exclude<TestInstance['children'][number], string>> = []
    flatten(root.container, nodes)
    return nodes
  }
  const input = (placeholder: string, value: string) => {
    const target = snapshot().find(
      (node) =>
        node.props.placeholder === placeholder && typeof node.props.onChangeText === 'function',
    )
    expect(target).toBeDefined()
    act(() => {
      ;(target!.props.onChangeText as (next: string) => void)(value)
    })
  }
  const inputValue = (placeholder: string): string => {
    const target = snapshot().find(
      (node) =>
        node.props.placeholder === placeholder && typeof node.props.onChangeText === 'function',
    )
    expect(target).toBeDefined()
    return String((target!.props.value as unknown) ?? '')
  }
  const codeValue = () =>
    snapshot().find(
      (node) =>
        node.props.accessibilityLabel === 'Six-digit pairing code' &&
        typeof node.props.onChangeText === 'function',
    )?.props.value
  const typeCode = (value: string) => {
    const codeInput = snapshot().find(
      (node) =>
        node.props.accessibilityLabel === 'Six-digit pairing code' &&
        typeof node.props.onChangeText === 'function',
    )
    expect(codeInput).toBeDefined()
    act(() => {
      ;(codeInput!.props.onChangeText as (next: string) => void)(value)
    })
  }
  const pressConnect = () => {
    const connect = snapshot().find((node) => node.props.testID === 'pair-connect')
    expect(connect).toBeDefined()
    pressNode(connect!)
  }
  return { root, snapshot, input, inputValue, codeValue, typeCode, pressConnect }
}

describe('PairScreen failed pairing', () => {
  beforeEach(() => {
    ;(SecureStore as unknown as { __data: Map<string, string> }).__data.clear()
    jest.clearAllMocks()
  })

  test('keeps the manual fields open and the typed code after a failure that is not a refusal', async () => {
    const session = sessionThatFails(new Error('Timed out waiting for hello.'))
    const { root, snapshot, input, inputValue, codeValue, typeCode, pressConnect } =
      mountPair(session)
    await settle()

    const toggle = snapshot().find(
      (node) =>
        typeof node.props.onPress === 'function' &&
        node.props.children === 'Desktop not found? Enter it manually',
    )
    expect(toggle).toBeDefined()
    pressNode(toggle!)
    expect(snapshot().some((node) => node.props.placeholder === '192.168.1.24')).toBe(true)
    expect(inputValue('192.168.1.24')).toBe('')
    expect(inputValue('47931')).toBe('47931')
    input('192.168.1.24', 'studio.local')
    input('47931', '12345')
    input('sha256:…', 'sha256:abc')
    typeCode('428137')
    pressConnect()
    await settle()

    expect(session.connect).toHaveBeenCalled()
    expect(inputValue('192.168.1.24')).toBe('studio.local')
    expect(inputValue('47931')).toBe('12345')
    expect(inputValue('sha256:…')).toBe('sha256:abc')
    expect(codeValue()).toBe('428137')
    act(() => root.unmount())
  })

  test('clears the typed code when the desktop refuses it', async () => {
    const session = sessionThatFails(new RemoteProtocolError('pairing_invalid', 'Wrong code.'))
    const { root, snapshot, typeCode, codeValue, pressConnect, input } = mountPair(session)
    await settle()
    pressNode(
      snapshot().find(
        (node) =>
          typeof node.props.onPress === 'function' &&
          node.props.children === 'Desktop not found? Enter it manually',
      )!,
    )
    input('192.168.1.24', '192.168.1.24')
    input('sha256:…', `sha256:${'a'.repeat(64)}`)
    typeCode('428137')
    pressConnect()
    await settle()

    expect(codeValue()).toBe('')
    act(() => root.unmount())
  })

  test('asks for the desktop address when only the code is typed', async () => {
    const session = sessionThatFails(new Error('unused'))
    const { root, snapshot, typeCode, pressConnect } = mountPair(session)
    await settle()
    typeCode('428137')
    pressConnect()
    await settle()

    expect(session.connect).not.toHaveBeenCalled()
    expect(
      snapshot().some(
        (node) =>
          node.props.children ===
          'Scan the QR code on your desktop, or open Desktop not found? to enter its address.',
      ),
    ).toBe(true)
    act(() => root.unmount())
  })
})
