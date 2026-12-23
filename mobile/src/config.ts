/**
 * Runtime configuration for the companion.
 *
 * The real pinned-TLS transport is the default whenever the native
 * `neutrafi-pinned-ws` module is in the build. Expo Go has no native module and
 * can only show the in-process demo desktop. `EXPO_PUBLIC_NEUTRAFI_TRANSPORT=mock`
 * forces the demo-only mode for tests and scripts.
 *
 * See README.md "Development build with the real transport".
 */
import appJson from '../app.json'
import { isNativeTransportAvailable } from './protocol/native'

/** The product version, shared with the desktop app and the plugin. */
export const APP_VERSION: string = appJson.expo.version

export type TransportMode = 'mock' | 'pinned'

export interface ResolvedTransport {
  mode: TransportMode
  /** Whether this build can pair with and connect to a real desktop. */
  real: boolean
}

/** Decide the transport from the environment and the native module. */
export function resolveTransport(
  env: string | undefined,
  nativeAvailable: boolean,
): ResolvedTransport {
  if (env?.trim().toLowerCase() === 'mock') return { mode: 'mock', real: false }
  return { mode: 'pinned', real: nativeAvailable }
}

function readTransportEnv(): string | undefined {
  try {
    return process.env.EXPO_PUBLIC_NEUTRAFI_TRANSPORT
  } catch {
    return undefined
  }
}

const resolved = resolveTransport(readTransportEnv(), isNativeTransportAvailable())

/** The forced mode; `pinned` unless the demo-only mode was requested. */
export const TRANSPORT_MODE: TransportMode = resolved.mode
/** True when the app can pair with a real desktop; false in Expo Go and forced mock builds. */
export const REAL_TRANSPORT_AVAILABLE: boolean = resolved.real

/** NFRP default TCP port from the protocol §3.1. */
const DEFAULT_PORT = 47_931
/** NFRP WebSocket path; the desktop advertises this in the QR/TXT records. */
const PROTOCOL_PATH = '/v1'

/** Build the WebSocket URL, bracketing bare IPv6 literals. */
export function websocketUrl(host: string, port = DEFAULT_PORT, path = PROTOCOL_PATH): string {
  const trimmed = host.trim().replace(/^\[(.*)]$/, '$1')
  if (!trimmed) throw new Error('The desktop address is empty.')
  const authority = trimmed.includes(':') ? `[${trimmed}]` : trimmed
  const normalizedPath = path.startsWith('/') ? path : `/${path}`
  return `wss://${authority}:${port}${normalizedPath}`
}
