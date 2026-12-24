import * as expo from 'expo'

import { randomNonce } from '../native'

jest.mock('expo', () => {
  const nativeModule = {}
  return { nativeModule, requireNativeModule: () => nativeModule }
})

const { nativeModule } = expo as unknown as { nativeModule: { randomNonce?: () => string } }

describe('randomNonce', () => {
  test('is what the platform gives', () => {
    nativeModule.randomNonce = () => '0f'.repeat(32)
    expect(randomNonce()).toBe('0f'.repeat(32))
  })

  test.each([
    ['no random source', undefined],
    ['a random source that fails', () => ''],
    ['too few bytes', () => '0f'.repeat(16)],
  ])('ends the pairing with %s', (_name, source) => {
    nativeModule.randomNonce = source
    expect(() => randomNonce()).toThrow(/cannot pair with a code/)
  })
})
