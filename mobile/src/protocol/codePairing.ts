/**
 * The check number for pairing with the typed code (protocol §6.1). It depends
 * on the certificate each side sees, so it differs when another device sits
 * between this phone and the desktop.
 */
import { sha256Hex } from './sha256'

const COMMITMENT_TEXT = 'neutrafi.remote pairing commitment v1'
const NUMBER_TEXT = 'neutrafi.remote pairing number v1'

/** What the check needs besides the messages of the desktop. */
export interface CodeCheck {
  /** Pin of the certificate that this connection really has. */
  pin: string
  /** 32 random bytes from a cryptographic source, as hex. */
  makeNonce: () => string
  /** Show the number; true when the person says that the computer shows the same one. */
  confirmNumber: (number: string) => Promise<boolean>
}

const PAIRING_STOPPED = {
  numbers_differ: 'The person did not see the same number on the computer.',
  commitment_mismatch: 'The desktop did not reveal the nonce it had promised.',
}

/** This phone ended the pairing. The code is used up. */
export class PairingStoppedError extends Error {
  constructor(readonly code: keyof typeof PAIRING_STOPPED) {
    super(PAIRING_STOPPED[code])
    this.name = 'PairingStoppedError'
  }
}

function hexBytes(hex: string): number[] {
  return (hex.match(/../g) ?? []).map((pair) => parseInt(pair, 16))
}

/** SHA-256 of an ASCII text and 32-byte values given as hex. */
function hashOf(text: string, ...values: string[]): string {
  const head = Array.from(text, (character) => character.charCodeAt(0))
  return sha256Hex(Uint8Array.from([...head, ...values.flatMap(hexBytes)]))
}

/** The commitment that belongs to the nonce of the desktop. */
export function commitmentOf(desktopNonce: string): string {
  return hashOf(COMMITMENT_TEXT, desktopNonce)
}

/** The six digits this phone shows. */
export function checkNumber(pin: string, phoneNonce: string, desktopNonce: string): string {
  const hash = hashOf(NUMBER_TEXT, pin.replace('sha256:', ''), phoneNonce, desktopNonce)
  // Eight bytes do not fit a JS number, so the remainder is taken after each byte.
  const number = hexBytes(hash.slice(0, 16)).reduce(
    (rest, byte) => (rest * 256 + byte) % 1_000_000,
    0,
  )
  return String(number).padStart(6, '0')
}
