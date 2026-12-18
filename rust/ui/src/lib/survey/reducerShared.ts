import { SURVEY_STEPS } from './types'
import type {
  CaptureSummary,
  CorrectionDesign,
  PermissionState,
  SavedRoomProfile,
  SurveyChannel,
  SurveyDraft,
  SurveyState,
} from './types'
import { STEP_INDEX } from './flow'
import { activePoints, capturedPoints, channelLabel } from './selectors'
import { clamp } from './draft'
import type { SurveyAction } from './surveyActions'

/** The action of one type, narrowed. */
export type ActionOf<K extends SurveyAction['type']> = Extract<SurveyAction, { type: K }>

/** Computes the next state for one action type. */
export type ActionHandler<K extends SurveyAction['type']> = (
  state: SurveyState,
  action: ActionOf<K>,
) => SurveyState

/**
 * One action group: a handler for each listed type. Listing a type that does
 * not exist, or leaving one out, is a compile error.
 */
export type ActionGroup<K extends SurveyAction['type']> = { [P in K]: ActionHandler<P> }

export function makeProfile(state: SurveyState): SavedRoomProfile {
  const active = activePoints(state).length
  return {
    version: 1,
    name: state.draft.name.trim() || 'Studio room',
    points: capturedPoints(state).length,
    activePoints: active,
    verifiedAt: Date.now(),
    rmsDb: state.verification?.rmsAfterDb ?? 1.4,
    rt60S: state.analysis?.rt60S ?? 0.31,
    safetyGainDb: state.design?.safetyGainDb ?? -4.5,
    latencyMs: state.design?.latencyMs ?? 2.1,
    stale: false,
  }
}

/** Attach the design's before / target / after curves when the design has them. */
export function withCurves(
  profile: SavedRoomProfile,
  design: CorrectionDesign | null,
): SavedRoomProfile {
  if (!design || design.before.length === 0 || design.after.length === 0) return profile
  return {
    ...profile,
    curves: { before: design.before, target: design.target, after: design.after },
  }
}

/** A spot left the average: drop the settle measure until the analysis runs again. */
export function staleConvergence(
  state: SurveyState,
  points: SurveyDraft['points'],
): Pick<SurveyState, 'convergence' | 'convergenceHistory'> {
  const spots = points.filter((point) => point.captured).length
  return {
    convergence: null,
    convergenceHistory: (state.convergenceHistory ?? []).filter((entry) => entry.spots <= spots),
  }
}

/** Shown when a refine opens on another output than the one it measured. */
export const REFINE_OUTPUT_CHANGED =
  'The output changed since this measurement. Check the setup and find your speakers again. Your spots are kept.'

export function withDraft(state: SurveyState, draft: SurveyDraft): SurveyState {
  return { ...state, draft: { ...draft, updatedAt: Date.now() } }
}

export function jumpTo(state: SurveyState, index: number): SurveyState {
  const nextIndex = clamp(index, 0, SURVEY_STEPS.length - 1)
  return {
    ...state,
    draft: { ...state.draft, step: SURVEY_STEPS[nextIndex].id },
    stepIndex: nextIndex,
    busy: null,
    progress: 0,
    error: null,
    ...(nextIndex > STEP_INDEX.measure
      ? { lastCapture: state.lastCapture }
      : { lastCapture: null }),
  }
}

export function normalizePermission(status: string): PermissionState {
  switch (status) {
    case 'authorized':
    case 'denied':
    case 'restricted':
    case 'notDetermined':
    case 'unknown':
      return status
    default:
      return 'unknown'
  }
}

export function summaryFor(
  state: SurveyState,
  pointId: string,
  channel: SurveyChannel = 'left',
): CaptureSummary {
  const captured = state.draft.points.filter(
    (point) => point.captured || point.id === pointId,
  ).length
  return {
    pointId,
    channel,
    accepted: true,
    message: `Point ${captured} ${channelLabel(channel)} accepted`,
  }
}
