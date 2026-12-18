import { presetById } from '@/lib/target'
import { normalizeRoomTarget } from '@/lib/roomTargets'
import type { SurveyState } from './types'
import { clamp } from './draft'
import { buildAnalysis, buildDesign } from './curves'
import { type ActionGroup, type ActionOf, withDraft } from './reducerShared'

/** Analysis, the correction design and the target and its settings. */

function analysisProgress(state: SurveyState, action: ActionOf<'analysisProgress'>): SurveyState {
  return { ...state, busy: 'analysis', progress: clamp(action.progress, 0, 100) }
}

function analysisDone(state: SurveyState, action: ActionOf<'analysisDone'>): SurveyState {
  return {
    ...state,
    analysis: action.analysis ?? buildAnalysis(state.draft),
    busy: null,
    progress: 100,
  }
}

function convergence(state: SurveyState, action: ActionOf<'convergence'>): SurveyState {
  const latest = action.convergence
  const history = (state.convergenceHistory ?? []).filter(
    (entry) => !latest || entry.spots < latest.spots,
  )
  if (latest?.changeDb != null) history.push({ spots: latest.spots, changeDb: latest.changeDb })
  return { ...state, convergence: latest, convergenceHistory: history }
}

function designProgress(state: SurveyState, action: ActionOf<'designProgress'>): SurveyState {
  return { ...state, busy: 'design', progress: clamp(action.progress, 0, 100) }
}

function designDone(state: SurveyState, action: ActionOf<'designDone'>): SurveyState {
  const analysis = state.analysis ?? buildAnalysis(state.draft)
  return {
    ...state,
    analysis,
    design: action.design ?? buildDesign(state.draft, analysis),
    busy: null,
    progress: 100,
  }
}

function setTargetPreset(state: SurveyState, action: ActionOf<'setTargetPreset'>): SurveyState {
  const preset = presetById(action.preset)
  return withDraft(
    { ...state, design: null, verification: null },
    { ...state.draft, targetPreset: action.preset, targetValues: { ...preset.values } },
  )
}

function setTargetValues(state: SurveyState, action: ActionOf<'setTargetValues'>): SurveyState {
  return withDraft(
    { ...state, design: null, verification: null },
    { ...state.draft, targetValues: { ...action.values } },
  )
}

function setRoomTarget(state: SurveyState, action: ActionOf<'setRoomTarget'>): SurveyState {
  return withDraft(
    { ...state, design: null, verification: null },
    {
      ...state.draft,
      roomTarget: normalizeRoomTarget(action.target),
      customTargetName: action.customName?.trim() || undefined,
    },
  )
}

function savedTargets(state: SurveyState, action: ActionOf<'savedTargets'>): SurveyState {
  return withDraft(state, { ...state.draft, savedTargets: action.list })
}

function setCompareTarget(state: SurveyState, action: ActionOf<'setCompareTarget'>): SurveyState {
  // Only what is compared changes; the design stays.
  return withDraft(state, { ...state.draft, compareTarget: action.choice })
}

function setCorrection(state: SurveyState, action: ActionOf<'setCorrection'>): SurveyState {
  return withDraft(
    { ...state, design: null, verification: null },
    { ...state.draft, correction: { ...state.draft.correction, ...action.patch } },
  )
}

export const analysisActions: ActionGroup<
  | 'analysisProgress'
  | 'analysisDone'
  | 'convergence'
  | 'designProgress'
  | 'designDone'
  | 'setTargetPreset'
  | 'setTargetValues'
  | 'setRoomTarget'
  | 'savedTargets'
  | 'setCompareTarget'
  | 'setCorrection'
> = {
  analysisProgress,
  analysisDone,
  convergence,
  designProgress,
  designDone,
  setTargetPreset,
  setTargetValues,
  setRoomTarget,
  savedTargets,
  setCompareTarget,
  setCorrection,
}
