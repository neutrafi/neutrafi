import { SURVEY_STEPS } from './types'
import type { SurveyDraft, SurveyState, SurveyStepId } from './types'

export const STEP_INDEX: Record<SurveyStepId, number> = {
  setup: 0,
  speakers: 1,
  levels: 2,
  area: 3,
  measure: 4,
  results: 5,
  target: 6,
  strength: 7,
  listen: 8,
  apply: 9,
}

/** Steps that only matter when the microphone is an input on this computer (none: a phone checks its level through its stream). */
const DEVICE_MIC_ONLY: ReadonlyArray<number> = []

/** The step indexes the survey walks through, in order. */
export function stepPath(draft: Pick<SurveyDraft, 'setup'>): number[] {
  return SURVEY_STEPS.map((_, index) => index).filter(
    (index) => !(draft.setup.micSource === 'phone' && DEVICE_MIC_ONLY.includes(index)),
  )
}

export function nextStepIndex(state: SurveyState): number {
  const path = stepPath(state.draft)
  return path.find((index) => index > state.stepIndex) ?? state.stepIndex
}

export function previousStepIndex(state: SurveyState): number {
  const path = stepPath(state.draft)
  return [...path].reverse().find((index) => index < state.stepIndex) ?? state.stepIndex
}

/**
 * Where a resumed draft opens. Captures always reopen Measure, so restored
 * and failed recordings are shown before anything is analysed again.
 */
export function resumeStepIndex(draft: SurveyDraft): number {
  const captured = draft.points.some(
    (point) =>
      point.captured ||
      Boolean(point.restoreError) ||
      Object.values(point.channels ?? {}).some(Boolean),
  )
  if (captured) return STEP_INDEX.measure
  const saved = draft.step ? STEP_INDEX[draft.step] : undefined
  return saved !== undefined && saved <= STEP_INDEX.measure && stepPath(draft).includes(saved)
    ? saved
    : STEP_INDEX.setup
}

/** Coarse phases shown in the header. */
export interface SurveyPhase {
  id: string
  label: string
  steps: number[]
}

export function surveyPhases(): SurveyPhase[] {
  const s = STEP_INDEX
  return [
    { id: 'setup', label: 'Setup', steps: [s.setup, s.speakers, s.levels] },
    { id: 'measure', label: 'Measure', steps: [s.area, s.measure] },
    { id: 'review', label: 'Review', steps: [s.results, s.target, s.strength] },
    { id: 'apply', label: 'Listen & apply', steps: [s.listen, s.apply] },
  ]
}

export function phaseIndexFor(stepIndex: number): number {
  return Math.max(
    0,
    surveyPhases().findIndex((phase) => phase.steps.includes(stepIndex)),
  )
}
