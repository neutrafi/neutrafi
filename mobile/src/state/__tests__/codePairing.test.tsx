import { act } from 'react'
import * as SecureStore from 'expo-secure-store'

import { mountConnected, settle, STORED } from './connectionHarness'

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
const PIN = `sha256:${'b'.repeat(64)}`

/** A phone without a pairing whose person typed the code. */
async function typedCode(commitment?: string) {
  const { harness, transports, behavior } = await mountConnected({})
  expect(harness.app.phase).toBe('pair')
  behavior.waitsForAllow = true
  behavior.commitment = commitment
  let result: string | undefined
  act(() => {
    void harness.app
      .pair({ code: '428137', host: '192.168.1.24', fingerprint: PIN })
      .then((value) => (result = value))
  })
  await settle()
  const [desktop] = transports
  const app = harness.app
  const answer = async (same: boolean) => {
    act(() => app.answerCheck(same))
    await settle()
  }
  const allow = async () => {
    act(() => desktop.signIn())
    await settle()
  }
  const knowsNothing = () => {
    expect(Object.fromEntries(stored)).toEqual({})
    expect(app.snapshot).toBeNull()
    expect(app.desktopName).toBe('')
    expect(app.capabilities).toEqual([])
    expect(app.connection).not.toBe('connected')
  }
  return { app, desktop, answer, allow, knowsNothing, result: () => result, root: harness.root }
}

describe('pairing with the typed code', () => {
  test.each([
    ['yes, then Allow', true],
    ['Allow, then yes', false],
  ])('stores and shows nothing before both: %s', async (_name, yesFirst) => {
    const phone = await typedCode()
    expect(phone.app.checkQuestion).toEqual({
      number: expect.stringMatching(/^[0-9]{6}$/),
      confirmed: false,
    })
    phone.knowsNothing()

    await (yesFirst ? phone.answer(true) : phone.allow())
    expect(phone.app.checkQuestion?.confirmed).toBe(yesFirst)
    phone.knowsNothing()
    act(() => phone.app.setVolume(10))
    expect(phone.desktop.sent.map((message) => message.type)).not.toContain('set_volume')

    await (yesFirst ? phone.allow() : phone.answer(true))
    expect(phone.result()).toBe('paired')
    expect(phone.app.connection).toBe('connected')
    expect(phone.app.checkQuestion).toBeNull()
    expect(stored.get('neutrafi.remote.certificatePin')).toBe(PIN)
    expect(stored.get('neutrafi.remote.sessionToken')).toBe(STORED['neutrafi.remote.sessionToken'])
    act(() => phone.root.unmount())
  })

  test('No stores nothing, says why and asks for a new code', async () => {
    const phone = await typedCode()
    await phone.answer(false)
    phone.knowsNothing()
    expect(phone.desktop.closed).toBe(true)
    expect(phone.app.checkQuestion).toBeNull()
    expect(phone.app.pairingError).toBe(
      'Pairing stopped. The numbers were not the same, so this may be another computer. Get a new code and try again.',
    )
    expect(phone.app.phase).toBe('pair')
    expect(phone.result()).toBe('refused')
    act(() => phone.root.unmount())
  })

  test('a wrong commitment ends the pairing without a question', async () => {
    const phone = await typedCode('cc'.repeat(32))
    phone.knowsNothing()
    expect(phone.app.checkQuestion).toBeNull()
    expect(phone.app.pairingError).toMatch(/did not pass the security check/)
    expect(phone.result()).toBe('refused')
    act(() => phone.root.unmount())
  })

  test('a connection that ends takes the question away', async () => {
    const phone = await typedCode()
    act(() => phone.desktop.drop())
    await settle()
    phone.knowsNothing()
    expect(phone.app.checkQuestion).toBeNull()
    expect(phone.result()).toBe('refused')
    act(() => phone.root.unmount())
  })
})
