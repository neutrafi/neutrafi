import { MIN_POINTS, MIN_SPOTS, clamp } from './draft'
import type { SurveyChannel, SurveyState } from './types'
import { STEP_INDEX } from './flow'
import {
  activePoints,
  capturedPoints,
  channelLabel,
  requiredChannels,
  suggestedPoint,
} from './selectors'
import {
  type ActionGroup,
  type ActionOf,
  jumpTo,
  staleConvergence,
  summaryFor,
  withDraft,
} from './reducerShared'
import { micKey } from './surveyMic'

/** Spots: measuring one, accepting or rejecting it, and the point list. */

function uncapturePoint(state: SurveyState, action: ActionOf<'uncapturePoint'>): SurveyState {
  const points = state.draft.points.map((point) => {
    if (point.id !== action.id) return point
    const channels = { ...(point.channels ?? {}) }
    if (action.channel) delete channels[action.channel]
    else for (const channel of requiredChannels(state)) delete channels[channel]
    return {
      ...point,
      captured: false,
      skipped: false,
      active: true,
      channels,
    }
  })
  return {
    ...withDraft(
      {
        ...state,
        analysis: null,
        design: null,
        verification: null,
        lastCapture: null,
        error: null,
      },
      { ...state.draft, points },
    ),
    busy: null,
    progress: 0,
    levelLive: null,
  }
}

function beginCapture(state: SurveyState): SurveyState {
  return { ...state, busy: 'capture', progress: 0, error: null }
}

function captureProgress(state: SurveyState, action: ActionOf<'captureProgress'>): SurveyState {
  return { ...state, progress: clamp(action.progress, 0, 100) }
}

function captureDone(state: SurveyState, action: ActionOf<'captureDone'>): SurveyState {
  const target = action.pointId
    ? state.draft.points.find((point) => point.id === action.pointId)
    : suggestedPoint(state)
  if (!target) return { ...state, busy: null, progress: 0, levelLive: null }
  const channels: Partial<Record<SurveyChannel, boolean>> = {
    ...(target.channels ?? {}),
  }
  for (const channel of requiredChannels(state)) channels[channel] = true
  const points = state.draft.points.map((point) =>
    point.id === target.id
      ? {
          ...point,
          captured: true,
          skipped: false,
          channels,
          mic: micKey(state.draft.setup),
          restored: false,
          restoreError: undefined,
        }
      : point,
  )
  const captured = points.filter((point) => point.captured).length
  const summary = action.summary ?? summaryFor(state, target.id)
  return {
    ...withDraft(
      {
        ...state,
        analysis: null,
        design: null,
        verification: null,
        lastCapture: {
          ...summary,
          pointId: target.id,
          accepted: true,
          message: summary.message || `Spot ${captured} accepted`,
        },
      },
      { ...state.draft, points },
    ),
    busy: null,
    progress: 100,
    levelLive: null,
  }
}

function captureChannelDone(
  state: SurveyState,
  action: ActionOf<'captureChannelDone'>,
): SurveyState {
  const target = action.pointId
    ? state.draft.points.find((point) => point.id === action.pointId)
    : suggestedPoint(state)
  if (!target) return { ...state, busy: null, progress: 0, levelLive: null }
  const channels: Partial<Record<SurveyChannel, boolean>> = {
    ...(target.channels ?? {}),
    [action.channel]: true,
  }
  const complete = requiredChannels(state).every((channel) => channels[channel] === true)
  const points = state.draft.points.map((point) =>
    point.id === target.id
      ? {
          ...point,
          captured: complete,
          skipped: false,
          channels,
          mic: micKey(state.draft.setup),
          restored: false,
          restoreError: complete ? undefined : point.restoreError,
        }
      : point,
  )
  const summary = action.summary ?? summaryFor(state, target.id, action.channel)
  return {
    ...withDraft(
      {
        ...state,
        analysis: null,
        design: null,
        verification: null,
        lastCapture: {
          ...summary,
          pointId: target.id,
          channel: action.channel,
          accepted: true,
          message:
            summary.message ||
            `${channelLabel(action.channel)} accepted · ${complete ? 'point complete' : 'measuring the other channel'}`,
        },
      },
      {
        ...state.draft,
        points,
        // A phone records at its own rate, and every later spot needs the same one.
        setup: {
          ...state.draft.setup,
          sampleRate: summary.sampleRate ?? state.draft.setup.sampleRate,
        },
      },
    ),
    busy: complete ? null : 'capture',
    progress: complete ? 100 : state.progress,
    levelLive: null,
  }
}

function captureSettled(state: SurveyState, action: ActionOf<'captureSettled'>): SurveyState {
  return {
    ...state,
    busy: null,
    progress: 100,
    levelLive: null,
    lastCapture: action.summary ?? state.lastCapture,
  }
}

function captureFailed(state: SurveyState, action: ActionOf<'captureFailed'>): SurveyState {
  return {
    ...state,
    busy: null,
    progress: 0,
    levelLive: null,
    error: action.message,
    errorDetail: action.detail ? { message: action.message, raw: action.detail } : null,
    lastCapture: {
      pointId: action.pointId ?? '',
      channel: action.channel,
      accepted: false,
      cancelled: action.cancelled ?? false,
      code: action.code,
      message: action.message,
    },
  }
}

function rejectCapture(state: SurveyState, action: ActionOf<'rejectCapture'>): SurveyState {
  const target = state.draft.points.find((point) => point.id === action.id)
  if (!target) return state
  const points = state.draft.points.map((point) =>
    point.id === action.id ? { ...point, captured: false, skipped: false, channels: {} } : point,
  )
  const attempts = state.retry?.pointId === action.id ? state.retry.attempts + 1 : 1
  return {
    ...withDraft(state, { ...state.draft, points }),
    ...staleConvergence(state, points),
    retry: { pointId: action.id, label: target.label, reason: action.reason, attempts },
    analysis: null,
    design: null,
    verification: null,
    lastCapture: null,
    error: null,
  }
}

function pauseCapture(state: SurveyState): SurveyState {
  return { ...state, busy: null, progress: 0 }
}

function finishEarly(state: SurveyState): SurveyState {
  const captured = capturedPoints(state).length
  if (captured < MIN_SPOTS) {
    return { ...state, error: `Measure at least ${MIN_SPOTS} spots before stopping.` }
  }
  return {
    ...withDraft(state, { ...state.draft, finishedEarly: true, step: 'results' }),
    stepIndex: STEP_INDEX.results,
    busy: 'analysis',
    progress: 0,
    analysis: null,
    design: null,
    verification: null,
    error: null,
  }
}

function skipPoint(state: SurveyState, action: ActionOf<'skipPoint'>): SurveyState {
  const points = state.draft.points.map((point) =>
    point.id === action.id && point.label !== '1'
      ? { ...point, skipped: true, captured: false, channels: {} }
      : point,
  )
  return {
    ...withDraft(state, { ...state.draft, points }),
    ...staleConvergence(state, points),
    retry: null,
    analysis: null,
    design: null,
    verification: null,
    error: action.id === state.draft.points[0]?.id ? 'The centre point cannot be skipped.' : null,
    lastCapture: null,
  }
}

function togglePoint(state: SurveyState, action: ActionOf<'togglePoint'>): SurveyState {
  const point = state.draft.points.find((candidate) => candidate.id === action.id)
  if (!point) return state
  const active = activePoints(state).length
  if (point.active && active <= MIN_POINTS) {
    return { ...state, error: `At least ${MIN_POINTS} active spots are needed.` }
  }
  const points = state.draft.points.map((candidate) =>
    candidate.id === action.id ? { ...candidate, active: !candidate.active } : candidate,
  )
  return {
    ...withDraft(
      { ...state, analysis: null, design: null, verification: null },
      {
        ...state.draft,
        points,
      },
    ),
    ...staleConvergence(state, points),
    error: null,
  }
}

function addPoints(state: SurveyState): SurveyState {
  return {
    ...jumpTo(state, STEP_INDEX.measure),
    analysis: null,
    design: null,
    verification: null,
  }
}

export const captureActions: ActionGroup<
  | 'uncapturePoint'
  | 'beginCapture'
  | 'captureProgress'
  | 'captureDone'
  | 'captureChannelDone'
  | 'captureSettled'
  | 'captureFailed'
  | 'rejectCapture'
  | 'pause'
  | 'finishEarly'
  | 'skipPoint'
  | 'togglePoint'
  | 'addPoints'
> = {
  uncapturePoint,
  beginCapture,
  captureProgress,
  captureDone,
  captureChannelDone,
  captureSettled,
  captureFailed,
  rejectCapture,
  pause: pauseCapture,
  finishEarly,
  skipPoint,
  togglePoint,
  addPoints,
}
