import type { SurveyState } from './types'
import { clamp } from './draft'
import { type ActionGroup, type ActionOf, makeProfile, withCurves } from './reducerShared'

/** Saving the profile, moving the sound for its check, verifying it, the phone pairing and the end of the survey. */

function saveProfile(state: SurveyState, action: ActionOf<'saveProfile'>): SurveyState {
  const savedProfile = withCurves(action.saved ?? makeProfile(state), state.design)
  return {
    ...state,
    // Another profile may have had the name already, and this one then got a number.
    draft: { ...state.draft, name: savedProfile.name },
    savedProfile,
    error: null,
    busy: null,
    progress: 100,
  }
}

function soundMoved(state: SurveyState, action: ActionOf<'soundMoved'>): SurveyState {
  return { ...state, soundMove: action.move }
}

function verifyProgress(state: SurveyState, action: ActionOf<'verifyProgress'>): SurveyState {
  return { ...state, busy: 'verify', progress: clamp(action.progress, 0, 100) }
}

function verifyDone(state: SurveyState): SurveyState {
  return {
    ...state,
    busy: null,
    progress: 100,
  }
}

function verificationMeasured(
  state: SurveyState,
  action: ActionOf<'verificationMeasured'>,
): SurveyState {
  return {
    ...state,
    verification: action.verification,
    verificationOutcome: action.verification.outcome,
    busy: null,
    progress: 100,
    levelLive: null,
    error: null,
  }
}

function setVerificationOutcome(
  state: SurveyState,
  action: ActionOf<'setVerificationOutcome'>,
): SurveyState {
  return { ...state, verificationOutcome: action.outcome, verification: null }
}

function skipVerification(state: SurveyState): SurveyState {
  return { ...state, accepted: true, verification: null, busy: null }
}

function acceptVerification(state: SurveyState): SurveyState {
  const verification = state.verification
  const base = state.savedProfile ?? makeProfile(state)
  const profile = verification
    ? {
        ...base,
        verifiedAt: Date.now(),
        rmsDb: verification.rmsAfterDb,
        stale: verification.outcome === 'fail',
      }
    : base
  return {
    ...state,
    accepted: true,
    verification,
    savedProfile: profile,
    busy: null,
    error: null,
  }
}

function finishSurvey(state: SurveyState): SurveyState {
  return { ...state, status: 'finished', busy: null }
}

function blindTest(state: SurveyState, action: ActionOf<'blindTest'>): SurveyState {
  return { ...state, blindTest: action.progress }
}

function phoneOpen(state: SurveyState): SurveyState {
  return { ...state, phone: 'waiting' }
}

function phonePaired(state: SurveyState): SurveyState {
  return { ...state, phone: 'paired' }
}

function phoneFailed(state: SurveyState): SurveyState {
  return { ...state, phone: 'failed' }
}

function phoneClose(state: SurveyState): SurveyState {
  return { ...state, phone: 'closed' }
}

export const verifyActions: ActionGroup<
  | 'saveProfile'
  | 'soundMoved'
  | 'verifyProgress'
  | 'verifyDone'
  | 'verificationMeasured'
  | 'setVerificationOutcome'
  | 'skipVerification'
  | 'acceptVerification'
  | 'finishSurvey'
  | 'blindTest'
  | 'phoneOpen'
  | 'phonePaired'
  | 'phoneFailed'
  | 'phoneClose'
> = {
  saveProfile,
  soundMoved,
  verifyProgress,
  verifyDone,
  verificationMeasured,
  setVerificationOutcome,
  skipVerification,
  acceptVerification,
  finishSurvey,
  blindTest,
  phoneOpen,
  phonePaired,
  phoneFailed,
  phoneClose,
}
