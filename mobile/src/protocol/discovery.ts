/**
 * Desktop discovery over mDNS (protocol §3). Any device on the network can
 * answer, so the address and the pin found here prove nothing: the check number
 * does when this phone pairs with the code (§6.1), and the saved pin after that.
 * A service is listed only when its TXT record is NFRP v1 with a valid pin and
 * a local address.
 */
import { browseDesktops, type FoundService } from './native'
import { isLocalHost } from './pairing'

/** How long one search listens, in ms. */
const BROWSE_MS = 3_000

const PIN = /^sha256:[0-9a-f]{64}$/

export interface FoundDesktop {
  name: string
  host: string
  port: number
  fingerprint: string
  pairingOpen: boolean
}

export type BrowseOutcome =
  { kind: 'found'; desktops: FoundDesktop[] } | { kind: 'none' } | { kind: 'refused' }

/** How many searches in a row may miss a listed desktop before it leaves the list. */
const MISSES_KEPT = 2

/** A desktop on the list, and how many searches in a row have missed it. */
export interface ListedDesktop extends FoundDesktop {
  missed: number
}

function toFoundDesktop(service: FoundService): FoundDesktop | null {
  const { txt } = service
  if (txt.v !== '1') return null
  if (txt.proto !== undefined && txt.proto !== 'wss') return null
  if (txt.path !== undefined && txt.path !== '/v1') return null
  const fingerprint = (txt.fp ?? '').toLowerCase()
  if (!PIN.test(fingerprint)) return null
  if (!Number.isInteger(service.port) || service.port < 1 || service.port > 65535) return null
  // iOS names the network interface of every address; only IPv6 link-local needs it.
  const host = service.host.includes(':') ? service.host : service.host.replace(/%.*$/, '')
  if (!isLocalHost(host)) return null
  return {
    name: txt.name || service.name,
    host,
    port: service.port,
    fingerprint,
    pairingOpen: txt.pair === '1',
  }
}

/** Browse for `BROWSE_MS` and list the usable desktops. */
export async function browseForDesktops(): Promise<BrowseOutcome> {
  try {
    const desktops = (await browseDesktops(BROWSE_MS)).flatMap((service) => {
      const desktop = toFoundDesktop(service)
      return desktop ? [desktop] : []
    })
    return desktops.length > 0 ? { kind: 'found', desktops } : { kind: 'none' }
  } catch (error) {
    const denied = (error as { code?: unknown } | null)?.code === 'local_network_denied'
    return denied ? { kind: 'refused' } : { kind: 'none' }
  }
}

/**
 * The list after one more search. A desktop keeps its place, also when it is
 * heard at another address, and new ones come last, so no row moves under a finger.
 */
export function mergeDesktops(shown: ListedDesktop[], found: FoundDesktop[]): ListedDesktop[] {
  const left = [...found]
  const take = (matches: (desktop: FoundDesktop) => boolean): FoundDesktop | undefined => {
    const index = left.findIndex(matches)
    return index < 0 ? undefined : left.splice(index, 1)[0]
  }
  const heard = shown.map((old) => take((now) => now.host === old.host && now.port === old.port))
  const kept = shown.flatMap((old, index) => {
    const now = heard[index] ?? take((other) => other.fingerprint === old.fingerprint)
    if (now) return [{ ...now, missed: 0 }]
    return old.missed < MISSES_KEPT ? [{ ...old, missed: old.missed + 1 }] : []
  })
  return [...kept, ...left.map((desktop) => ({ ...desktop, missed: 0 }))]
}

/**
 * Where the saved desktop is now, found by its pin (protocol §3.3). Null when no
 * usable service carries the pin, or when it is still at the saved address.
 */
export async function findMovedDesktop(
  pin: string,
  saved: { host?: string; port?: number },
): Promise<{ host: string; port: number } | null> {
  const outcome = await browseForDesktops()
  if (outcome.kind !== 'found') return null
  const match = outcome.desktops.find((desktop) => desktop.fingerprint === pin.toLowerCase())
  if (!match) return null
  if (match.host === saved.host && match.port === saved.port) return null
  return { host: match.host, port: match.port }
}
