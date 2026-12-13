import { useEffect, useState } from 'react'
import * as api from '@/lib/api'
import type { SavedRoomTarget } from '@/lib/roomTargets'

/** Saved targets of the active room profile, empty for any other profile. */
export function useActiveSavedTargets(): SavedRoomTarget[] {
  const [saved, setSaved] = useState<SavedRoomTarget[]>([])
  useEffect(() => {
    let cancelled = false
    void (async () => {
      try {
        const list = await api.profileList()
        if (!list.activeId) return
        const profile = await api.profileGet(list.activeId)
        if (!cancelled && profile.correction.mode === 'room') {
          setSaved(profile.correction.savedTargets ?? [])
        }
      } catch {
        // Saved targets are a shortcut; the library works without them.
      }
    })()
    return () => {
      cancelled = true
    }
  }, [])
  return saved
}
