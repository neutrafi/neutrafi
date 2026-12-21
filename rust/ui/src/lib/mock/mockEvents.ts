import { REMOTE_STATUS_EVENT } from '../remoteEvents'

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

export function resetMockEvents(): void {
  listeners.clear()
}
