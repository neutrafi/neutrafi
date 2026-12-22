import { useCallback, useEffect, useState } from 'react'
import {
  getMediaKeysStatus,
  subscribeMediaKeysChanges,
  type MediaKeysStatus,
} from '@/lib/volumeApi'

function errorText(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause)
}

/**
 * The volume-key status, kept current from `media-keys://changed` and on
 * window focus. Shared by first launch, Settings and the Home notice.
 */
export function useMediaKeysStatus() {
  const [status, setStatus] = useState<MediaKeysStatus | null>(null)
  const [error, setError] = useState<string | null>(null)

  const refresh = useCallback(async () => {
    try {
      setStatus(await getMediaKeysStatus())
      setError(null)
    } catch (cause) {
      setError(errorText(cause))
    }
  }, [])

  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | undefined
    void getMediaKeysStatus().then(
      (next) => {
        if (!cancelled) setStatus(next)
      },
      (cause: unknown) => {
        if (!cancelled) setError(errorText(cause))
      },
    )
    void subscribeMediaKeysChanges((next) => {
      if (cancelled) return
      setStatus(next)
      setError(null)
    }).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    const onFocus = () => {
      if (!cancelled) void refresh()
    }
    window.addEventListener('focus', onFocus)
    return () => {
      cancelled = true
      unlisten?.()
      window.removeEventListener('focus', onFocus)
    }
  }, [refresh])

  return { status, error, refresh, setStatus }
}
