import { REMOTE_STATUS_EVENT } from '../remoteEvents'
import type { VolumeChange } from '../volumeApi'

type Listener = (payload: unknown) => void

const listeners = new Map<string, Set<Listener>>()

export function mockListen(event: string, onEvent: (payload: unknown) => void): () => void {
  let set = listeners.get(event)
  if (!set) {
    set = new Set()
    listeners.set(event, set)
  }
  set.add(onEvent)
  return () => {
    set.delete(onEvent)
    if (set.size === 0) listeners.delete(event)
  }
}

function mockEmit(event: string, payload?: unknown): void {
  for (const listener of [...(listeners.get(event) ?? [])]) listener(payload)
}

export function emitMockRemoteStatus(): void {
  mockEmit(REMOTE_STATUS_EVENT)
}

/** The desktop also sends this for an EQ change, because the headroom follows the EQ. */
export function emitMockCorrection(): void {
  mockEmit('correction://changed')
}

/** System audio started or stopped, which also decides if a software volume is heard. */
export function emitMockAudio(volume: VolumeChange): void {
  mockEmit('audio://changed')
  mockEmit('volume://changed', volume)
}

export function resetMockEvents(): void {
  listeners.clear()
}
