import { useEffect, useRef } from 'react'
import type { RemoteViewSpec } from '@/lib/remoteView'
import {
  onRemoteAction,
  remoteViewClear,
  remoteViewPublish,
  type RemoteActionNotice,
} from '@/lib/remoteViewApi'

/** The protocol allows 4 views a second; changes in between coalesce. */
const MIN_GAP_MS = 250

/**
 * Keep the phone showing `spec`; identical views are not sent again. A pause
 * (off, or a step that publishes its own view) forgets what was sent.
 */
export function usePublishRemoteView(spec: RemoteViewSpec | null, enabled: boolean): void {
  const key = enabled && spec ? JSON.stringify(spec) : null
  const latest = useRef<string | null>(null)
  const sent = useRef<string | null>(null)
  const sentAt = useRef(0)
  const timer = useRef<number | null>(null)

  useEffect(() => {
    latest.current = key
    if (!key) sent.current = null
    if (!key || key === sent.current || timer.current !== null) return
    const wait = Math.max(0, sentAt.current + MIN_GAP_MS - Date.now())
    timer.current = window.setTimeout(() => {
      timer.current = null
      const current = latest.current
      if (!current || current === sent.current) return
      sent.current = current
      sentAt.current = Date.now()
      const view = JSON.parse(current) as RemoteViewSpec
      void remoteViewPublish(view.view, view.actions, view.data).catch(() => undefined)
    }, wait)
  }, [key])

  useEffect(
    () => () => {
      if (timer.current !== null) window.clearTimeout(timer.current)
    },
    [],
  )
}

/** Stop showing a survey step on the phone when the caller unmounts. */
export function useClearRemoteViewOnExit(enabled: boolean): void {
  useEffect(() => {
    if (!enabled) return
    return () => void remoteViewClear().catch(() => undefined)
  }, [enabled])
}

/** Hear the phone's actions while `enabled`; the newest handler always runs. */
export function useRemoteActions(
  handler: (notice: RemoteActionNotice) => void,
  enabled: boolean,
): void {
  const current = useRef(handler)
  useEffect(() => {
    current.current = handler
  })
  useEffect(() => {
    if (!enabled) return
    let cancelled = false
    let stop: (() => void) | null = null
    void onRemoteAction((notice) => current.current(notice))
      .then((unlisten) => {
        if (cancelled) unlisten()
        else stop = unlisten
      })
      .catch(() => undefined)
    return () => {
      cancelled = true
      stop?.()
    }
  }, [enabled])
}
