import { act } from 'react'
import * as SecureStore from 'expo-secure-store'

import { advance, dropCurrent, mountConnected, settle, STORED } from './connectionHarness'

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

jest.mock('../../protocol/audio', () => ({
  ensureMicPermission: jest.fn(async () => true),
}))

jest.mock('../foreground', () => ({
  onAppForeground: () => () => undefined,
  onAppBackground: () => () => undefined,
}))

;(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true

const stored = (SecureStore as unknown as { __data: Map<string, string> }).__data

describe('a reconnect that goes wrong', () => {
  beforeEach(() => {
    jest.useFakeTimers()
    jest.clearAllMocks()
  })
  afterEach(() => jest.useRealTimers())

  test('a secure store that cannot be read once keeps the pairing', async () => {
    const { harness, transports } = await mountConnected()
    dropCurrent(transports)
    await settle()
    ;(SecureStore.getItemAsync as jest.Mock).mockRejectedValueOnce(new Error('keychain locked'))
    await advance(1_000)
    expect(harness.app.phase).toBe('ready')
    expect(Object.fromEntries(stored)).toEqual(STORED)

    await advance(2_000)
    expect(harness.app.connection).toBe('connected')
    act(() => harness.root.unmount())
  })

  test('a link that drops while the pairing is saved is tried again', async () => {
    const { harness, transports } = await mountConnected()
    dropCurrent(transports)
    await settle()
    let saved: () => void = () => undefined
    ;(SecureStore.setItemAsync as jest.Mock).mockImplementationOnce(
      () => new Promise<void>((resolve) => (saved = resolve)),
    )
    await advance(1_000)
    expect(transports).toHaveLength(2)
    dropCurrent(transports)
    await settle()
    await act(async () => saved())
    await settle()
    expect(harness.app.connection).toBe('offline')

    await advance(2_000)
    expect(transports).toHaveLength(3)
    expect(harness.app.connection).toBe('connected')
    act(() => harness.root.unmount())
  })

  test('a link that drops while a new pairing is saved is tried again', async () => {
    const { harness, transports } = await mountConnected()
    let saved: () => void = () => undefined
    ;(SecureStore.setItemAsync as jest.Mock).mockImplementationOnce(
      () => new Promise<void>((resolve) => (saved = resolve)),
    )
    act(() => {
      void harness.app.pair({
        code: '428137',
        host: '192.168.1.60',
        fingerprint: `sha256:${'b'.repeat(64)}`,
      })
    })
    await settle()
    expect(transports).toHaveLength(2)
    dropCurrent(transports)
    await act(async () => saved())
    await settle()
    expect(harness.app.connection).toBe('offline')
    await advance(1_000)
    expect(transports).toHaveLength(3)
    expect(harness.app.connection).toBe('connected')
    act(() => harness.root.unmount())
  })
})
