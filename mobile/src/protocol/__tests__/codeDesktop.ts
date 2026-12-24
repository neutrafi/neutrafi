import { commitmentOf } from '../codePairing'
import { makeMessage } from '../messages'
import type { Message } from '../types'

export const PHONE_NONCE = 'a1'.repeat(32)
const DESKTOP_NONCE = 'b2'.repeat(32)

/** What a desktop answers while a phone pairs with the typed code, up to the question (§6.1). */
export function codeStep(
  message: Message,
  commitment = commitmentOf(DESKTOP_NONCE),
): Message | null {
  if (message.type === 'auth' && message.payload.method === 'pairing_code')
    return makeMessage('s-code-1', 'pairing_commitment', { commitment })
  if (message.type === 'pairing_nonce')
    return makeMessage('s-code-2', 'pairing_reveal', { nonce: DESKTOP_NONCE })
  return null
}
