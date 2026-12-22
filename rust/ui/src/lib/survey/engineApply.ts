import type { SurveyAction } from './reducer'
import type { SurveyProviders } from './engineTypes'
import { isDemoSurvey } from './selectors'
import { saveRoomProfile } from './storage'
import type { SavedRoomProfile, SurveyBusy, SurveyState } from './types'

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

/** Save the new filter, then check it at the seat. */
export function createApplyTasks(deps: ApplyTaskDeps) {
  const { providers, getState, commit, simulateVerify, runProvider, runMeasured } = deps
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
        return providers.verify!(getState().draft, getState().design)
      },
      (result) => commit({ type: 'verificationMeasured', verification: result.verification }),
    )
  }
  return {
    saveProfile,
    verify,
    async saveAndVerify(startAudio?: StartAudio) {
      commit({ type: 'busy', busy: 'save' })
      await startAudio?.()
      // Left while the audio started: nothing may be saved any more.
      if (getState().status !== 'active') return
      await saveProfile()
      if (getState().savedProfile) await verify()
    },
  }
}
