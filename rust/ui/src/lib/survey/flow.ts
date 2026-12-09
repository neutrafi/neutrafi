import { SURVEY_STEPS } from './types'
import type { SurveyDraft, SurveyFlow, SurveyState, SurveyStepId } from './types'

export const STEP_INDEX: Record<SurveyStepId, number> = {
  setup: 0,
  mic: 1,
  level: 2,
  anchors: 3,
  points: 4,
  measure: 5,
  analyze: 6,
  target: 7,
  design: 8,
  apply: 9,
  verify: 10,
}

/** Steps Quick mode never shows: the defaults are applied for the person. */
const QUICK_SKIPPED: ReadonlyArray<number> = [
  STEP_INDEX.anchors,
  STEP_INDEX.points,
  STEP_INDEX.target,
  STEP_INDEX.design,
]
/** Steps that only matter when the microphone is an input on this Mac. */
const DEVICE_MIC_ONLY: ReadonlyArray<number> = [STEP_INDEX.mic, STEP_INDEX.level]

/** The step indexes the current flow walks through, in order. */
export function stepPath(draft: Pick<SurveyDraft, 'flow' | 'setup'>): number[] {
  return SURVEY_STEPS.map((_, index) => index).filter(
    (index) =>
      !(draft.flow === 'quick' && QUICK_SKIPPED.includes(index)) &&
      !(draft.setup.micSource === 'phone' && DEVICE_MIC_ONLY.includes(index)),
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

/** Coarse phases shown in the header. Quick shows four, Detailed five. */
export interface SurveyPhase {
  id: string
  label: string
  steps: number[]
}

export function surveyPhases(flow: SurveyFlow): SurveyPhase[] {
  const s = STEP_INDEX
  return flow === 'quick'
    ? [
        { id: 'setup', label: 'Setup', steps: [s.setup, s.mic, s.level] },
        { id: 'measure', label: 'Measure', steps: [s.measure] },
        { id: 'review', label: 'Review & apply', steps: [s.analyze, s.apply] },
        { id: 'verify', label: 'Verify', steps: [s.verify] },
      ]
    : [
        { id: 'setup', label: 'Setup', steps: [s.setup, s.mic, s.level] },
        { id: 'measure', label: 'Measure', steps: [s.anchors, s.points, s.measure] },
        { id: 'review', label: 'Review', steps: [s.analyze, s.target, s.design] },
        { id: 'apply', label: 'Apply', steps: [s.apply] },
        { id: 'verify', label: 'Verify', steps: [s.verify] },
      ]
}

export function phaseIndexFor(flow: SurveyFlow, stepIndex: number): number {
  return Math.max(
    0,
    surveyPhases(flow).findIndex((phase) => phase.steps.includes(stepIndex)),
  )
}
