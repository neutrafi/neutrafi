/** The pairing saved in the platform secure store: read after a restart, written after pairing. */
import * as SecureStore from 'expo-secure-store'

import { registerSecret } from '../log/eventLog'
import type { PairOptions } from '../protocol/session'
import {
  DEMO_KEY,
  DESKTOP_KEY,
  HOST_KEY,
  PIN_KEY,
  PORT_KEY,
  SESSION_KEY,
  TOKEN_KEY,
} from './appStateTypes'

export interface StoredPairing {
  storedToken: string | null
  storedSession: string | null
  storedHost: string | null
  storedPort: string | null
  storedPin: string | null
  storedDemo: string | null
}

export const EMPTY_STORED: StoredPairing = {
  storedToken: null,
  storedSession: null,
  storedHost: null,
  storedPort: null,
  storedPin: null,
  storedDemo: null,
}

/** Read every saved pairing key; an unavailable secure store reads as nothing saved. */
export async function readStoredPairing(): Promise<StoredPairing> {
  try {
    const [storedToken, storedSession, storedHost, storedPort, storedPin, storedDemo] =
      await Promise.all([
        SecureStore.getItemAsync(TOKEN_KEY),
        SecureStore.getItemAsync(SESSION_KEY),
        SecureStore.getItemAsync(HOST_KEY),
        SecureStore.getItemAsync(PORT_KEY),
        SecureStore.getItemAsync(PIN_KEY),
        SecureStore.getItemAsync(DEMO_KEY),
      ])
    return { storedToken, storedSession, storedHost, storedPort, storedPin, storedDemo }
  } catch {
    return EMPTY_STORED
  }
}

export async function rememberPairing(
  info: { desktopName: string; pairingToken?: string; sessionToken?: string },
  options: PairOptions,
): Promise<void> {
  try {
    if (info.pairingToken) await SecureStore.setItemAsync(TOKEN_KEY, info.pairingToken)
    if (info.sessionToken) await SecureStore.setItemAsync(SESSION_KEY, info.sessionToken)
    for (const value of [info.pairingToken, info.sessionToken]) registerSecret(value)
    await SecureStore.setItemAsync(DESKTOP_KEY, info.desktopName)
    if (options.demo) {
      await SecureStore.setItemAsync(DEMO_KEY, '1')
      await Promise.all([
        SecureStore.deleteItemAsync(HOST_KEY),
        SecureStore.deleteItemAsync(PORT_KEY),
        SecureStore.deleteItemAsync(PIN_KEY),
      ])
    } else {
      await SecureStore.deleteItemAsync(DEMO_KEY)
      if (options.host) await SecureStore.setItemAsync(HOST_KEY, options.host)
      if (options.port) await SecureStore.setItemAsync(PORT_KEY, String(options.port))
      if (options.fingerprint) {
        await SecureStore.setItemAsync(PIN_KEY, options.fingerprint.toLowerCase())
      }
    }
  } catch {
    // The demo still works if the platform secure store is unavailable.
  }
}
