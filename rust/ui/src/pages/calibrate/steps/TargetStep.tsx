import { type StepProps } from './shared'
import { useState } from 'react'
import { CustomTargetEditor } from '@/components/target/CustomTargetEditor'
import { TargetLibrary } from '@/components/target/TargetLibrary'
import { useRoomTargetCatalog } from '@/components/target/useRoomTargetCatalog'
import { useActiveSavedTargets } from '@/components/target/useActiveSavedTargets'
import { roomPresetName } from '@/lib/roomTargets'
import { mockRoomCurve } from '@/lib/survey'

/* ------------------------------------------------------------------ */
/* Step 7 — Target                                                    */
/* ------------------------------------------------------------------ */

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
        // The room profile does not exist yet: the survey keeps the name and adds
        // the target to the room's saved targets when it saves the profile.
        onSave={async (name, custom) => {
          engine.setRoomTarget(custom, name)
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
      compareChoice={state.draft.compareTarget}
      onCompareChoice={(choice) => engine.setCompareTarget(choice)}
    />
  )
}
