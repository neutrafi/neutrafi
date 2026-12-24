/** The pairing saved in the platform secure store: read after a restart, written after pairing. */
import * as SecureStore from 'expo-secure-store'

import { registerSecret } from '../log/eventLog'
import type { PairOptions, RemoteSession } from '../protocol/session'
import {
  DEMO_KEY,
  DESKTOP_KEY,
  HOST_KEY,
  PIN_KEY,
  PORT_KEY,
  SESSION_KEY,
  TOKEN_KEY,
} from './appStateTypes'

/**
 * The saved pairing as options for `connect`, or null when there is none; an
 * unavailable secure store reads as nothing saved.
 */
export async function readStoredPairing(
  mode: RemoteSession['mode'],
): Promise<(PairOptions & { token: string }) | null> {
  try {
    const [token, session, host, port, pin, demo] = await Promise.all([
      SecureStore.getItemAsync(TOKEN_KEY),
      SecureStore.getItemAsync(SESSION_KEY),
      SecureStore.getItemAsync(HOST_KEY),
      SecureStore.getItemAsync(PORT_KEY),
      SecureStore.getItemAsync(PIN_KEY),
      SecureStore.getItemAsync(DEMO_KEY),
    ])
    for (const value of [token, session]) registerSecret(value)
    if (!token) return null
    const sessionToken = session ?? undefined
    // The demo desktop has no address and no certificate.
    if (mode === 'mock' || demo === '1' || (!host && !pin)) {
      return { demo: true, token, sessionToken }
    }
    if (!host || !pin) return null
    return {
      token,
      sessionToken,
      host,
      port: Number(port) > 0 ? Number(port) : undefined,
      fingerprint: pin,
    }
  } catch {
    return null
  }
}

/** Delete the saved pairing. */
export async function forgetStoredPairing(): Promise<void> {
  try {
    await Promise.all(
      [TOKEN_KEY, SESSION_KEY, DESKTOP_KEY, HOST_KEY, PORT_KEY, PIN_KEY, DEMO_KEY].map((key) =>
        SecureStore.deleteItemAsync(key),
      ),
    )
  } catch {
    // Best effort.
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
