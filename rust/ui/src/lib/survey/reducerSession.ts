import { sameRoomTarget } from '@/lib/roomTargets'
import { SURVEY_STEPS } from './types'
import type { SurveyChannel, SurveyState } from './types'
import { STEP_INDEX, resumeStepIndex } from './flow'
import { createDraft } from './draft'
import { createInitialState, pointChannelDone, requiredChannels } from './selectors'
import { type ActionGroup, type ActionOf, withDraft } from './reducerShared'

/** A new survey, starting at setup. */
function startSurvey(_state: SurveyState, action: ActionOf<'start'>): SurveyState {
  return {
    ...createInitialState(createDraft({ step: 'setup' })),
    status: 'active',
    demo: action.demo,
  }
}

function verifyStart(_state: SurveyState, action: ActionOf<'verifyStart'>): SurveyState {
  const initial = createInitialState(action.draft)
  return {
    ...initial,
    status: 'active',
    stepIndex: STEP_INDEX.setup,
    verify: { profileId: action.profileId },
    draft: { ...initial.draft, step: 'setup' },
  }
}

function resumeSurvey(_state: SurveyState, action: ActionOf<'resume'>): SurveyState {
  const initial = createInitialState(action.draft ?? createDraft())
  const stepIndex = resumeStepIndex(initial.draft)
  return {
    ...initial,
    status: 'active',
    stepIndex,
    seatAnchor: initial.draft.seatAnchor ?? null,
    draft: { ...initial.draft, step: SURVEY_STEPS[stepIndex].id },
  }
}

function refineSurvey(_state: SurveyState, action: ActionOf<'refine'>): SurveyState {
  const initial = createInitialState(action.draft)
  // Spots skipped last time can be measured now. Kept spots, and which of
  // them are averaged, stay exactly as saved.
  const points = initial.draft.points.map((point) =>
    point.captured ? point : { ...point, skipped: false },
  )
  return {
    ...initial,
    status: 'active',
    stepIndex: STEP_INDEX.measure,
    draft: { ...initial.draft, points, finishedEarly: false, step: 'measure' },
    seatAnchor: action.seatAnchor ?? null,
    refine: {
      profileId: action.profileId,
      kept: points.filter((point) => point.captured).length,
      roomTarget: action.roomTarget,
    },
  }
}

/**
 * Refine starts from the target its room has now, which may have changed on the
 * EQ page. A target picked in a refine that was left stays while the room keeps
 * the one it had then.
 */
function refineTarget(state: SurveyState, action: ActionOf<'refineTarget'>): SurveyState {
  if (!state.refine) return state
  const { target } = action
  const changed = !sameRoomTarget(target, state.refine.roomTarget ?? state.draft.roomTarget)
  const next = { ...state, refine: { ...state.refine, roomTarget: target } }
  return changed
    ? withDraft(next, { ...state.draft, roomTarget: target, customTargetName: undefined })
    : next
}

/** Mark each point's channels from the recordings the desktop still has. */
function applyRestored(state: SurveyState, action: ActionOf<'restored'>): SurveyState {
  const expected = requiredChannels(state)
  const points = state.draft.points.map((point) => {
    const channels: Partial<Record<SurveyChannel, boolean>> = {}
    let reason: string | undefined = point.restoreError
    let restored = false
    for (const channel of expected) {
      // A phone recording ("both") covers every required channel at its position.
      const capture = action.captures.find(
        (item) =>
          item.pointId === point.id && (item.channel === channel || item.channel === 'both'),
      )
      if (capture) {
        channels[channel] = true
        restored = true
        continue
      }
      if (!pointChannelDone(point, channel) && !(point.captured && !point.channels)) continue
      reason ??=
        action.failures.find(
          (failure) => failure.position === point.id && failure.channel === channel,
        )?.reason ?? 'recording is missing'
    }
    return {
      ...point,
      channels,
      captured: expected.every((channel) => channels[channel] === true),
      restored,
      restoreError: reason,
    }
  })
  const refine = state.refine
    ? { ...state.refine, kept: points.filter((point) => point.captured).length }
    : state.refine
  return { ...withDraft(state, { ...state.draft, points }), busy: null, progress: 0, refine }
}

function exitSurvey(state: SurveyState, action: ActionOf<'exit'>): SurveyState {
  return {
    ...state,
    status: 'idle',
    busy: null,
    progress: 0,
    phone: 'closed',
    error: null,
    draft: action.keepDraft ? state.draft : createDraft(),
  }
}

function loadDemo(state: SurveyState, action: ActionOf<'demoLoaded'>): SurveyState {
  return {
    ...state,
    status: 'active',
    stepIndex: STEP_INDEX.results,
    draft: { ...action.draft, step: 'results', updatedAt: Date.now() },
    analysis: action.analysis,
    design: action.design,
    busy: null,
    progress: 100,
    error: null,
    demo: true,
  }
}

function setBusy(state: SurveyState, action: ActionOf<'busy'>): SurveyState {
  return { ...state, busy: action.busy, progress: action.progress ?? state.progress }
}

function setError(state: SurveyState, action: ActionOf<'error'>): SurveyState {
  return { ...state, error: action.message, busy: null }
}

function dismissError(state: SurveyState): SurveyState {
  return { ...state, error: null }
}

export const sessionActions: ActionGroup<
  | 'start'
  | 'verifyStart'
  | 'resume'
  | 'refine'
  | 'refineTarget'
  | 'restored'
  | 'exit'
  | 'demoLoaded'
  | 'busy'
  | 'error'
  | 'dismissError'
> = {
  start: startSurvey,
  verifyStart,
  resume: resumeSurvey,
  refine: refineSurvey,
  refineTarget,
  restored: applyRestored,
  exit: exitSurvey,
  demoLoaded: loadDemo,
  busy: setBusy,
  error: setError,
  dismissError,
}
