import { type StepProps } from './shared'
import { useEffect, useState } from 'react'
import { CustomTargetEditor } from '@/components/target/CustomTargetEditor'
import { TargetLibrary } from '@/components/target/TargetLibrary'
import { useRoomTargetCatalog } from '@/components/target/useRoomTargetCatalog'
import * as api from '@/lib/api'
import { roomPresetName, type SavedRoomTarget } from '@/lib/roomTargets'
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
  const [editing, setEditing] = useState(false)
  const measured = state.analysis?.average ?? mockRoomCurve('average', state.draft.targetValues)
  const target = state.draft.roomTarget
  if (editing) {
    return (
      <CustomTargetEditor
        base={target}
        baseName={
          catalog?.find((card) => card.id === target.preset)?.name ?? roomPresetName(target.preset)
        }
        // The room profile does not exist yet, so saving picks the target for this design.
        onSave={async (_name, custom) => {
          engine.setRoomTarget(custom)
          setEditing(false)
        }}
        onCancel={() => setEditing(false)}
      />
    )
  }
  return (
    <TargetLibrary
      catalog={catalog}
      catalogError={error}
      target={target}
      onTarget={(next) => engine.setRoomTarget(next)}
      measured={measured}
      savedTargets={savedTargets}
      onCustom={() => setEditing(true)}
    />
  )
}
