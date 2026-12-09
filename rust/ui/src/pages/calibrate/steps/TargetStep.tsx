import { type StepProps } from './shared'
import { useEffect, useState } from 'react'
import { TargetLibrary } from '@/components/target/TargetLibrary'
import { useRoomTargetCatalog } from '@/components/target/useRoomTargetCatalog'
import * as api from '@/lib/api'
import type { SavedRoomTarget } from '@/lib/roomTargets'
import { mockRoomCurve } from '@/lib/survey'

/* ------------------------------------------------------------------ */
/* Step 7 — Target                                                    */
/* ------------------------------------------------------------------ */

/** Saved targets of the active room profile, empty for any other profile. */
function useActiveSavedTargets(): SavedRoomTarget[] {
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

export function TargetStep({ state, engine }: StepProps) {
  const { catalog, error } = useRoomTargetCatalog()
  const savedTargets = useActiveSavedTargets()
  const measured = state.analysis?.average ?? mockRoomCurve('average', state.draft.targetValues)
  return (
    <TargetLibrary
      catalog={catalog}
      catalogError={error}
      target={state.draft.roomTarget}
      onTarget={(target) => engine.setRoomTarget(target)}
      measured={measured}
      savedTargets={savedTargets}
    />
  )
}
