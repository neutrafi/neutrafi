import { RemoteProtocolError, RequestTimeoutError } from '../client'
import { PairingStoppedError } from '../codePairing'
import { plainErrorText } from '../errorText'

describe('plainErrorText', () => {
  test('a refused code becomes a sentence, not the code', () => {
    const text = plainErrorText(new RemoteProtocolError('pairing_invalid', 'Wrong code.'))
    expect(text).toMatch(/six-digit code on your desktop/)
    expect(text).not.toMatch(/pairing_invalid/)
  })

  test('a silent desktop says so in plain words', () => {
    const text = plainErrorText(new RequestTimeoutError('hello'))
    expect(text).toMatch(/did not answer in time/)
    expect(text).not.toMatch(/hello_ack|Timed out/)
  })

  test('an unknown code keeps the desktop wording, which is written to be user-safe', () => {
    expect(plainErrorText(new RemoteProtocolError('internal', 'Try again later.'))).toBe(
      'Try again later.',
    )
  })

  test('a native pin mismatch is explained without the code', () => {
    const native = Object.assign(new Error('pin_mismatch'), { code: 'pin_mismatch' })
    expect(plainErrorText(native)).toMatch(/Pair this phone again/)
  })

  test('No on this phone says what it can mean and what to do', () => {
    expect(plainErrorText(new PairingStoppedError('numbers_differ'))).toBe(
      'Pairing stopped. The numbers were not the same, so this may be another computer. Get a new code and try again.',
    )
  })

  test('a plain error passes through and an empty one falls back', () => {
    expect(plainErrorText(new Error('Enter the six-digit pairing code.'))).toBe(
      'Enter the six-digit pairing code.',
    )
    expect(plainErrorText(undefined)).toBe('Could not reach that desktop.')
  })
})
