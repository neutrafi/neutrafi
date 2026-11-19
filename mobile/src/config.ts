/**
 * Runtime configuration for the companion.
 *
 * The default is the in-process mock desktop so `expo start`, Expo Go and the
 * Jest suite work without a laptop. A development build can opt into the real
 * pinned-TLS transport with:
 *
 *   EXPO_PUBLIC_NEUTRAFI_TRANSPORT=pinned npx expo start --dev-client
 *
 * See README.md "Development build with the real transport".
 */

export type TransportMode = 'mock' | 'pinned'

function readTransportEnv(): string | undefined {
  try {
    return process.env.EXPO_PUBLIC_NEUTRAFI_TRANSPORT
  } catch {
    return undefined
  }
}

export const TRANSPORT_MODE: TransportMode =
  readTransportEnv()?.trim().toLowerCase() === 'pinned' ? 'pinned' : 'mock'

/** NFRP default TCP port from the protocol §3.1. */
export const DEFAULT_PORT = 47_931
/** NFRP WebSocket path; the desktop advertises this in the QR/TXT records. */
export const PROTOCOL_PATH = '/v1'

/** Build the WebSocket URL, bracketing bare IPv6 literals. */
export function websocketUrl(host: string, port = DEFAULT_PORT, path = PROTOCOL_PATH): string {
  const trimmed = host.trim().replace(/^\[(.*)]$/, '$1')
  if (!trimmed) throw new Error('The desktop address is empty.')
  const authority = trimmed.includes(':') ? `[${trimmed}]` : trimmed
  const normalizedPath = path.startsWith('/') ? path : `/${path}`
  return `wss://${authority}:${port}${normalizedPath}`
}
