import { useEffect, useState } from 'react'
import { roomTargetCatalog, roomTargetCurve, type RoomCurveInfo } from '@/lib/roomApi'
import type { ResponsePoint, RoomTarget } from '@/types'

/** The room target library from `room_target_catalog`; `null` while loading. */
export function useRoomTargetCatalog(): { catalog: RoomCurveInfo[] | null; error: string | null } {
  const [catalog, setCatalog] = useState<RoomCurveInfo[] | null>(null)
  const [error, setError] = useState<string | null>(null)
  useEffect(() => {
    let cancelled = false
    roomTargetCatalog().then(
      (entries) => {
        if (!cancelled) setCatalog(entries)
      },
      (reason: unknown) => {
        if (!cancelled) setError(reason instanceof Error ? reason.message : String(reason))
      },
    )
    return () => {
      cancelled = true
    }
  }, [])
  return { catalog, error }
}

/** The curve for `target` from `room_target_curve`; empty while loading, or when `target` is null. */
export function useRoomTargetCurve(target: RoomTarget | null): ResponsePoint[] {
  const [curve, setCurve] = useState<ResponsePoint[]>([])
  const key = target ? JSON.stringify(target) : ''
  useEffect(() => {
    if (!key) return
    let cancelled = false
    roomTargetCurve(JSON.parse(key) as RoomTarget).then(
      (points) => {
        if (!cancelled) setCurve(points)
      },
      () => {
        if (!cancelled) setCurve([])
      },
    )
    return () => {
      cancelled = true
    }
  }, [key])
  // The last curve stays up while the next one loads, so sliders do not flicker.
  return key ? curve : []
}
