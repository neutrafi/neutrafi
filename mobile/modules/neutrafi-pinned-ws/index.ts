/**
 * Local Expo module surface.
 *
 * The app talks to this through `src/protocol/native.ts`; importing the module
 * directly is only useful in a development build.
 */
import { requireNativeModule } from 'expo'

/** One `_neutrafi._tcp` service: instance name, resolved host and port, TXT keys. */
export interface FoundService {
  name: string
  host: string
  port: number
  txt: Record<string, string>
}

const NeutrafiPinnedWs = requireNativeModule('NeutrafiPinnedWs')

/**
 * Browse for `timeoutMs` (500–10000) and resolve with the services found.
 * Rejects with code `local_network_denied` on iOS when Local Network is off.
 */
export function browse(timeoutMs: number): Promise<FoundService[]> {
  return NeutrafiPinnedWs.browse(timeoutMs)
}

export default NeutrafiPinnedWs
