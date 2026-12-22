import { normalizeMeasureError } from '@/lib/measureApi'
import type { SurveyAction } from './reducer'
import type { SurveyProviders } from './engineTypes'
import { isDemoSurvey } from './selectors'
import { saveRoomProfile } from './storage'
import type { SavedRoomProfile, SeatResponse, SurveyBusy, SurveyState } from './types'

type Busy = Exclude<SurveyBusy, null>
type Run = <T>(busy: Busy, task: () => Promise<T>, done: (value: T) => void) => Promise<void>

/** Turns the main switch on, which starts live audio. It shows its own failure. */
type StartAudio = () => Promise<void>

interface ApplyTaskDeps {
  providers: SurveyProviders | undefined
  getState: () => SurveyState
  commit: (action: SurveyAction) => void
  simulateVerify: () => Promise<void>
  runProvider: Run
  /** Like `runProvider`, with progress that moves while a sweep plays. */
  runMeasured: Run
}

/** Measure the filter in use, save the new one, then check that at the same seat. */
export function createApplyTasks(deps: ApplyTaskDeps) {
  const { providers, getState, commit, simulateVerify, runProvider, runMeasured } = deps
  /** The seat through the filter that the last save replaced, for its check. */
  let previous: SeatResponse | null = null
  /** Brings the sound back to its route when nothing is saved after all. */
  let undoMove: (() => Promise<unknown> | undefined) | null = null
  /** The new filter is for the measured speakers, so the sound goes there for good. */
  const playOnMeasured = async () => {
    const { draft } = getState()
    const move = await providers?.playOnMeasured?.(draft)
    if (!move) return
    undoMove = () => providers?.playAsBefore?.(draft, move)
    commit({ type: 'soundMoved', move })
  }
  /** False when the person stopped it, and then nothing is saved. */
  const measurePrevious = async (startAudio?: StartAudio) => {
    previous = null
    undoMove = null
    let done = false
    await runMeasured(
      'verify',
      async () => {
        await startAudio?.()
        if (isDemoSurvey(getState())) return null
        const { draft, refine } = getState()
        // The check after the save says why the sound could not move.
        await playOnMeasured().catch(() => undefined)
        try {
          return (await providers?.measurePrevious?.(draft, refine?.profileId)) ?? null
        } catch (error: unknown) {
          if (normalizeMeasureError(error).code === 'measure.cancelled') throw error
          // The new filter is worth saving without it: the check then compares
          // with the room as it was measured.
          return null
        }
      },
      (seat) => {
        previous = seat
        done = true
      },
    )
    // Left while the sweep played: nothing may be saved any more.
    return done && getState().status === 'active'
  }
  const persistSaved = (saved?: SavedRoomProfile) => {
    commit({ type: 'saveProfile', saved })
    const { savedProfile } = getState()
    if (savedProfile) saveRoomProfile(savedProfile)
  }
  const saveProfile = async () => {
    if (!providers?.save) {
      persistSaved()
      return
    }
    const { draft, refine, analysis, design, verification } = getState()
    await runProvider(
      'save',
      () =>
        providers.save!({ draft, profileId: refine?.profileId, analysis, design, verification }),
      persistSaved,
    )
  }
  const verify = async (startAudio?: StartAudio) => {
    // A demo has no seat: skip the sweep and let Apply finish without a verdict.
    if (isDemoSurvey(getState())) {
      commit({ type: 'skipVerification' })
      return
    }
    if (!providers?.verify) return simulateVerify()
    await runMeasured(
      'verify',
      async () => {
        await startAudio?.()
        await playOnMeasured()
        return providers.verify!(getState().draft, getState().design, previous)
      },
      (result) => commit({ type: 'verificationMeasured', verification: result.verification }),
    )
  }
  return {
    saveProfile,
    verify,
    async saveAndVerify(startAudio?: StartAudio) {
      const measured = await measurePrevious(startAudio)
      if (measured) await saveProfile()
      if (measured && getState().savedProfile) await verify()
      else if (undoMove) {
        const undo = undoMove
        undoMove = null
        commit({ type: 'soundMoved', move: null })
        await undo()?.catch(() => undefined)
      }
    },
  }
}
