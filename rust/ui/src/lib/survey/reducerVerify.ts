import type { SurveyState, VerificationResult } from './types'
import { clamp } from './draft'
import { buildVerification } from './curves'
import { type ActionGroup, type ActionOf, makeProfile, withCurves } from './reducerShared'

/** Saving the profile, verifying it, the phone pairing and the end of the survey. */

function saveProfile(state: SurveyState, action: ActionOf<'saveProfile'>): SurveyState {
  return {
    ...state,
    savedProfile: withCurves(action.saved ?? makeProfile(state), state.design),
    error: null,
    busy: null,
    progress: 100,
  }
}

function verifyProgress(state: SurveyState, action: ActionOf<'verifyProgress'>): SurveyState {
  return { ...state, busy: 'verify', progress: clamp(action.progress, 0, 100) }
}

function verifyDone(state: SurveyState): SurveyState {
  return {
    ...state,
    verification: buildVerification(state.verificationOutcome, {
      latencyMs: state.design?.latencyMs,
      rt60S: state.analysis?.rt60S,
    }),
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
  const verification: VerificationResult =
    state.verification ??
    buildVerification(state.verificationOutcome, {
      latencyMs: state.design?.latencyMs,
      rt60S: state.analysis?.rt60S,
    })
  const profile = {
    ...(state.savedProfile ?? makeProfile({ ...state, verification })),
    verifiedAt: Date.now(),
    rmsDb: verification.rmsAfterDb,
    stale: verification.outcome === 'fail',
  }
  return {
    ...state,
    accepted: true,
    verification,
    savedProfile: profile,
    busy: null,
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
