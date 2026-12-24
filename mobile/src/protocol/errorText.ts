/**
 * Plain sentences for errors the person sees. The raw code stays in the phone
 * log (`logError` prefixes it), so support can still match what happened.
 */
import { RemoteProtocolError, RequestTimeoutError } from './client'

const PLAIN_BY_CODE: Record<string, string> = {
  numbers_differ:
    'Pairing stopped. The numbers were not the same, so this may be another computer. Get a new code and try again.',
  commitment_mismatch:
    'Pairing stopped. The computer did not pass the security check, so this may be another computer. Get a new code and try again.',
  pairing_invalid:
    'That code or pairing token was not accepted. Check the six-digit code on your desktop.',
  pairing_expired:
    'The pairing window on your desktop has closed. Open pairing on your desktop again.',
  rate_limited: 'Your desktop asked to wait before the next try. Wait a moment, then try again.',
  unsupported_version:
    'This app and your desktop use different protocol versions. Update the app or the desktop.',
  pin_mismatch:
    'The desktop does not match the saved pairing certificate. Pair this phone again from the desktop.',
}

/** The protocol or native code of an error, if it has one. */
export function codeOf(error: unknown): string | undefined {
  const code = (error as { code?: unknown } | null)?.code
  return typeof code === 'string' ? code : undefined
}

/** The sentence to show for `error`; unknown codes fall back to the desktop's own wording. */
export function plainErrorText(error: unknown): string {
  if (error instanceof RequestTimeoutError) {
    return 'Your desktop did not answer in time. Check it is on the same Wi-Fi, then try again.'
  }
  const code = codeOf(error)
  if (code !== undefined && PLAIN_BY_CODE[code]) return PLAIN_BY_CODE[code]
  if (error instanceof RemoteProtocolError && error.message) return error.message
  if (error instanceof Error && error.message) return error.message
  return 'Could not reach that desktop.'
}
