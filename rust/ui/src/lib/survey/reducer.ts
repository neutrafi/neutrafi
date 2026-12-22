import type { SurveyState } from './types'
import type { SurveyAction } from './surveyActions'
import type { ActionGroup } from './reducerShared'
import { sessionActions } from './reducerSession'
import { navigationActions } from './reducerNavigation'
import { setupActions } from './reducerSetup'
import { deviceActions } from './reducerDevices'
import { captureActions } from './reducerCapture'
import { analysisActions } from './reducerAnalysis'
import { verifyActions } from './reducerVerify'

export type { SurveyAction } from './surveyActions'
export { REFINE_OUTPUT_CHANGED, normalizePermission } from './reducerShared'

/**
 * Every action type, each in exactly one group. The type of this table is
 * checked against the action union, so an action without a handler fails to
 * compile.
 */
const actionHandlers: ActionGroup<SurveyAction['type']> = {
  ...sessionActions,
  ...navigationActions,
  ...setupActions,
  ...deviceActions,
  ...captureActions,
  ...analysisActions,
  ...verifyActions,
}

/** Next state for one action. An unknown type at runtime leaves the state as it is. */
export function surveyReducer(state: SurveyState, action: SurveyAction): SurveyState {
  if (!Object.hasOwn(actionHandlers, action.type)) return state
  // Each handler takes the action of its own type; the table is keyed by that type.
  const handle = actionHandlers[action.type] as (
    state: SurveyState,
    action: SurveyAction,
  ) => SurveyState
  const next = handle(state, action)
  // Other settings make another filter, and Apply has not saved that one yet.
  return next.design === state.design ? next : { ...next, savedProfile: null }
}
