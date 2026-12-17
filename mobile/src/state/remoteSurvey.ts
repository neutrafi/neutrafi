/**
 * v1.3 phone remote state: the latest `remote_view` and `position_update` for
 * the survey this phone follows. Pure reducer so the message handler stays
 * thin and the revision rules stay testable (LOCAL_PROTOCOL §7).
 */
import type { CaptureRequest, PositionUpdate, RemoteView } from '../protocol/types'

export interface RemoteSurveyState {
  /** Survey this phone follows; null until the first view or position arrives. */
  surveyId: string | null
  view: RemoteView | null
  position: PositionUpdate | null
}

export const initialRemoteSurvey: RemoteSurveyState = {
  surveyId: null,
  view: null,
  position: null,
}

export type RemoteSurveyEvent =
  | { type: 'view'; view: RemoteView }
  | { type: 'position'; position: PositionUpdate }
  | { type: 'leave' }

export function remoteSurveyReducer(
  state: RemoteSurveyState,
  event: RemoteSurveyEvent,
): RemoteSurveyState {
  switch (event.type) {
    case 'view': {
      const view = event.view
      // Views for another survey never reach this phone's screen.
      if (state.surveyId !== null && view.surveyId !== state.surveyId) return state
      // A newer revision replaces the current view; a delayed old one is dropped.
      if (
        state.view &&
        view.surveyId === state.view.surveyId &&
        view.revision < state.view.revision
      ) {
        return state
      }
      return {
        surveyId: view.surveyId,
        view,
        // The dot only belongs to the survey on screen.
        position:
          state.position && state.position.surveyId === view.surveyId ? state.position : null,
      }
    }
    case 'position': {
      const position = event.position
      if (state.surveyId !== null && position.surveyId !== state.surveyId) return state
      return { ...state, surveyId: position.surveyId, position }
    }
    case 'leave':
      return initialRemoteSurvey
    default:
      return state
  }
}

/** Desktop views that lead a capture (LOCAL_PROTOCOL `capture_request`). */
const LEADING_VIEWS: ReadonlySet<RemoteView['view']> = new Set(['measure', 'apply'])

/**
 * While the desktop leads the measurement (`remote_view` on Measure or Apply),
 * it decides when to measure, so a `capture_request` that arrives then starts
 * recording without a tap. `view` is the desktop's view when the request
 * arrived. Each request object starts once; a retry arrives as a new request.
 * Without a leading view (an older desktop, or another step) the phone waits
 * for a tap.
 */
export function shouldAutoCapture(input: {
  view: RemoteView | null
  request: CaptureRequest | null
  capturing: boolean
  lastStarted: CaptureRequest | null
}): boolean {
  return Boolean(
    input.view &&
    LEADING_VIEWS.has(input.view.view) &&
    input.request &&
    !input.capturing &&
    input.request !== input.lastStarted,
  )
}
