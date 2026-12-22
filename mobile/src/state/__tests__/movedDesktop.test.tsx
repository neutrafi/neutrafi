import { act } from 'react'
import { createRoot } from 'test-renderer'
import * as SecureStore from 'expo-secure-store'

import type { SessionInfo } from '../../protocol/session'
import type { RemoteSession } from '../../protocol/session'
import { browseDesktops } from '../../protocol/native'
import { AppStateProvider } from '../AppState'
import { DESKTOP_KEY, HOST_KEY, PIN_KEY, PORT_KEY, TOKEN_KEY } from '../appStateTypes'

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

jest.mock('../foreground', () => ({
  onAppForeground: () => () => undefined,
  onAppBackground: () => () => undefined,
}))

;(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true

const PIN = `sha256:${'9f'.repeat(32)}`
const SAVED = { host: '192.168.1.24', port: '47931' }
const MOVED = { host: '192.168.1.40', port: '47932' }

const browse = browseDesktops as jest.MockedFunction<typeof browseDesktops>

function txtService(host: string, port: number, fp: string) {
  return {
    name: 'Studio Mac',
    host,
    port,
    txt: { v: '1', name: 'Studio Mac', pair: '1', fp },
  }
}

/** A session whose connect succeeds only at `reachable`; every call is recorded. */
function sessionReachableAt(reachable: { host: string; port: number } | null) {
  const connect = jest.fn(
    async (options: { host?: string; port?: number }): Promise<SessionInfo> => {
      if (!reachable || options.host !== reachable.host || options.port !== reachable.port) {
        throw new Error('Could not connect.')
      }
      return { desktopName: 'Studio Mac' }
    },
  )
  const session: RemoteSession = {
    mode: 'network',
    onMessage: () => () => undefined,
    onClose: () => () => undefined,
    connect,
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
  return { session, connect }
}

async function settle(): Promise<void> {
  for (let index = 0; index < 60; index += 1) {
    await act(async () => {
      await Promise.resolve()
    })
  }
}

function savePairing(): void {
  const data = (SecureStore as unknown as { __data: Map<string, string> }).__data
  data.clear()
  data.set(TOKEN_KEY, 'pairing-token-0123456789abcdef0123')
  data.set(DESKTOP_KEY, 'Studio Mac')
  data.set(HOST_KEY, SAVED.host)
  data.set(PORT_KEY, SAVED.port)
  data.set(PIN_KEY, PIN)
}

function mount(session: RemoteSession) {
  const root = createRoot()
  act(() => {
    root.render(
      <AppStateProvider session={session}>
        <></>
      </AppStateProvider>,
    )
  })
  return root
}

describe('saved desktop moved', () => {
  beforeEach(() => {
    jest.clearAllMocks()
    savePairing()
  })

  test('finds the desktop by its pin, connects once more and saves the new address', async () => {
    browse.mockResolvedValue([txtService(MOVED.host, Number(MOVED.port), PIN)])
    const { session, connect } = sessionReachableAt({ host: MOVED.host, port: Number(MOVED.port) })
    const root = mount(session)
    await settle()

    expect(connect).toHaveBeenCalledTimes(2)
    expect(connect.mock.calls[0][0]).toMatchObject({ host: SAVED.host, port: 47931 })
    expect(connect.mock.calls[1][0]).toMatchObject({
      host: MOVED.host,
      port: 47932,
      fingerprint: PIN,
    })
    const data = (SecureStore as unknown as { __data: Map<string, string> }).__data
    expect(data.get(HOST_KEY)).toBe(MOVED.host)
    expect(data.get(PORT_KEY)).toBe(MOVED.port)
    expect(data.get(PIN_KEY)).toBe(PIN)
    act(() => root.unmount())
  })

  test('never connects to a service whose pin differs from the saved pin', async () => {
    browse.mockResolvedValue([txtService(MOVED.host, 47932, `sha256:${'ab'.repeat(32)}`)])
    const { session, connect } = sessionReachableAt(null)
    const root = mount(session)
    await settle()

    expect(browse).toHaveBeenCalled()
    expect(connect).toHaveBeenCalledTimes(1)
    const data = (SecureStore as unknown as { __data: Map<string, string> }).__data
    expect(data.get(HOST_KEY)).toBe(SAVED.host)
    act(() => root.unmount())
  })

  test('retries only once when the new address also fails', async () => {
    browse.mockResolvedValue([txtService(MOVED.host, Number(MOVED.port), PIN)])
    const { session, connect } = sessionReachableAt(null)
    const root = mount(session)
    await settle()

    expect(connect).toHaveBeenCalledTimes(2)
    act(() => root.unmount())
  })
})
