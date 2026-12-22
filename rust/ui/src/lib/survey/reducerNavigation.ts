import { MIN_SPOTS } from './draft'
import type { SurveyState } from './types'
import { STEP_INDEX, nextStepIndex, previousStepIndex } from './flow'
import { canContinue, canGoToStep, capturedPoints, currentStep } from './selectors'
import { type ActionGroup, type ActionOf, jumpTo } from './reducerShared'
import { levelKey } from './surveyMic'

function goToStep(state: SurveyState, action: ActionOf<'goto'>): SurveyState {
  if (!canGoToStep(state, action.index) || state.busy) return state
  return jumpTo(state, action.index)
}

function goBack(state: SurveyState): SurveyState {
  if (state.busy || state.stepIndex === 0) return state
  return jumpTo(state, previousStepIndex(state))
}

function goNext(state: SurveyState): SurveyState {
  if (!canContinue(state)) return state
  const step = currentStep(state).id
  if (step === 'apply') return state
  if (step === 'measure' && capturedPoints(state).length < MIN_SPOTS) {
    return { ...state, error: `Measure at least ${MIN_SPOTS} spots.` }
  }
  const nextIndex = nextStepIndex(state)
  const nextState = jumpTo(state, nextIndex)
  if (step === 'levels') {
    return { ...nextState, draft: { ...nextState.draft, levelMic: levelKey(state.draft.setup) } }
  }
  if (nextIndex === STEP_INDEX.results) {
    return {
      ...nextState,
      analysis: null,
      design: null,
      verification: null,
      busy: 'analysis',
      progress: 0,
    }
  }
  return nextState
}

export const navigationActions: ActionGroup<'goto' | 'next' | 'back'> = {
  goto: goToStep,
  next: goNext,
  back: goBack,
}
