import { useEffect, useState } from 'react'
import { getAppsState, subscribeAppsChanges, type AppsState } from '../lib/appsApi'

/** The app list, read on mount and again on every apps change, from wherever it came. */
export function useAppsState() {
  const [state, setState] = useState<AppsState | null>(null)
  const [error, setError] = useState<string | null>(null)
  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | undefined
    const refresh = () => {
      // A failed read keeps the last list; the Apps tab shows the error.
      getAppsState().then(
        (next) => {
          if (cancelled) return
          setState(next)
          setError(null)
        },
        (caught: unknown) => {
          if (!cancelled) setError(caught instanceof Error ? caught.message : String(caught))
        },
      )
    }
    refresh()
    void subscribeAppsChanges(refresh).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [])
  return { state, error, update: setState }
}
