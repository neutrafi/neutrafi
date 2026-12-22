import { useEffect, useState } from 'react'
import * as api from '@/lib/api'
import type { SavedRoomTarget } from '@/lib/roomTargets'
import { outputSounds } from '@/lib/soundsApi'
import { measuredOutput, type SurveyState } from '@/lib/survey'

/**
 * Saved targets a survey can pick: those of the room it refines, or else of
 * the room the measured output uses. Empty when there is no such room.
 */
export function useSurveySavedTargets(
  state: Pick<SurveyState, 'draft' | 'refine'>,
): SavedRoomTarget[] {
  const refined = state.refine?.profileId
  const measured = measuredOutput(state.draft)
  const [saved, setSaved] = useState<SavedRoomTarget[]>([])
  useEffect(() => {
    let cancelled = false
    const read = async (): Promise<SavedRoomTarget[]> => {
      let id: string | null | undefined = refined
      if (!id) {
        const { playing, sounds } = await outputSounds()
        id = sounds[measured ?? playing ?? '']?.correction
      }
      if (!id) return []
      const { correction } = await api.profileGet(id)
      return correction.mode === 'room' ? (correction.savedTargets ?? []) : []
    }
    // Saved targets are a shortcut; the library works without them.
    void read()
      .catch(() => [])
      .then((list) => {
        if (!cancelled) setSaved(list)
      })
    return () => {
      cancelled = true
    }
  }, [measured, refined])
  return saved
}
