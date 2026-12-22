import { type StepProps } from './shared'
import { useMemo, useState } from 'react'
import { CustomTargetEditor } from '@/components/target/CustomTargetEditor'
import { TargetLibrary } from '@/components/target/TargetLibrary'
import { useRoomTargetCatalog } from '@/components/target/useRoomTargetCatalog'
import { useSurveySavedTargets } from '@/components/target/useSurveySavedTargets'
import { roomPresetName, saveRoomTargetAs } from '@/lib/roomTargets'

/* ------------------------------------------------------------------ */
/* Step 7 — Target                                                    */
/* ------------------------------------------------------------------ */

export function TargetStep({ state, engine }: StepProps) {
  const { catalog, error } = useRoomTargetCatalog()
  const roomSaved = useSurveySavedTargets(state)
  const draftSaved = state.draft.savedTargets
  const savedTargets = useMemo(() => {
    let list = [...roomSaved]
    for (const entry of draftSaved ?? []) {
      const result = saveRoomTargetAs(list, entry.name, entry.target)
      if (result.ok) list = result.list
    }
    return list
  }, [roomSaved, draftSaved])
  /** Refuses a name the room has no place for, before the survey keeps it. */
  const checkName = (name: string) => {
    const kept = state.refine ? savedTargets : (draftSaved ?? [])
    const result = saveRoomTargetAs(kept, name, state.draft.roomTarget)
    if (!result.ok) throw new Error(result.error)
  }
  const [editing, setEditing] = useState(false)
  const measured = state.analysis?.average
  const target = state.draft.roomTarget
  if (editing) {
    return (
      <CustomTargetEditor
        base={target}
        baseName={
          catalog?.find((card) => card.id === target.preset)?.name ?? roomPresetName(target.preset)
        }
        // The room profile does not exist yet: the survey keeps the name and adds
        // the target to the room's saved targets when it saves the profile.
        onSave={async (name, custom) => {
          checkName(name)
          engine.setRoomTarget(custom, name)
          await engine.saveTargetAs(name)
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
      onSaveAs={async (name) => {
        checkName(name)
        await engine.saveTargetAs(name)
      }}
      onCustom={() => setEditing(true)}
      compareChoice={state.draft.compareTarget}
      onCompareChoice={(choice) => engine.setCompareTarget(choice)}
    />
  )
}
