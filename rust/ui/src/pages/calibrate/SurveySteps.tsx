import {
  BUDGET_BY_ID,
  SURVEY_STEPS,
  activePoints,
  budgetProgress,
  capturedPoints,
  type SurveyEngine,
  type SurveyState,
} from '@/lib/survey'
import { SetupStep } from './steps/SetupStep'
import { MicStep } from './steps/MicStep'
import { LevelStep } from './steps/LevelStep'
import { AnchorsStep } from './steps/AnchorsStep'
import { PointsStep } from './steps/PointsStep'
import { MeasureStep } from './steps/MeasureStep'
import { AnalysisStep } from './steps/AnalysisStep'
import { TargetStep } from './steps/TargetStep'
import { DesignStep } from './steps/DesignStep'
import { ApplyStep } from './steps/ApplyStep'
import { VerifyStep } from './steps/VerifyStep'
import { QuickWorkingStep, QuickReviewStep } from './steps/QuickSteps'

export function SurveyStepBody({
  state,
  engine,
  onOpenPhone,
  onCancel,
}: {
  state: SurveyState
  engine: SurveyEngine
  onOpenPhone: () => void
  onCancel: () => void
}) {
  if (state.draft.flow === 'quick') {
    if (state.stepIndex === 6 && (state.busy !== null || !state.design)) {
      return <QuickWorkingStep state={state} engine={engine} />
    }
    if (state.stepIndex === 9) return <QuickReviewStep state={state} engine={engine} />
  }
  switch (state.stepIndex) {
    case 0:
      return <SetupStep state={state} engine={engine} />
    case 1:
      return <MicStep state={state} engine={engine} />
    case 2:
      return <LevelStep state={state} engine={engine} />
    case 3:
      return <AnchorsStep state={state} engine={engine} />
    case 4:
      return <PointsStep state={state} engine={engine} onOpenPhone={onOpenPhone} />
    case 5:
      return <MeasureStep state={state} engine={engine} onCancel={onCancel} />
    case 6:
      return <AnalysisStep state={state} engine={engine} />
    case 7:
      return <TargetStep state={state} engine={engine} />
    case 8:
      return <DesignStep state={state} engine={engine} />
    case 9:
      return <ApplyStep state={state} engine={engine} />
    case 10:
      return <VerifyStep state={state} engine={engine} />
    default:
      return <SetupStep state={state} engine={engine} />
  }
}

/** Heading for the current step; Quick merges design and apply into one review. */
export function stepHeading(state: SurveyState): string {
  if (state.draft.flow === 'quick') {
    if (state.stepIndex === 6 && (state.busy !== null || !state.design)) return 'Preparing review'
    if (state.stepIndex === 9) return 'Review & apply'
  }
  return SURVEY_STEPS[Math.min(Math.max(state.stepIndex, 0), SURVEY_STEPS.length - 1)].heading
}

/** Footer primary label/behaviour for the current step. */
export function primaryAction(state: SurveyState): {
  label: string
  disabled: boolean
  action: 'next' | 'capture' | 'finish' | 'save-verify' | 'accept' | 'verify' | 'check-level'
  hint: string | null
} {
  const busy = state.busy !== null
  const quick = state.draft.flow === 'quick'
  if (quick && state.stepIndex === 2) {
    return { label: 'Check level & continue', disabled: busy, action: 'check-level', hint: null }
  }
  if (quick && state.stepIndex === 6) {
    return {
      label: 'Review',
      disabled: busy || !state.design,
      action: 'next',
      hint: state.design ? null : 'Preparing the correction…',
    }
  }
  switch (state.stepIndex) {
    case 4: {
      const progress = budgetProgress(state)
      if (progress.captured >= progress.budget) {
        return { label: 'Analyse points', disabled: busy, action: 'next', hint: null }
      }
      return {
        label: progress.captured === 0 ? 'Start capturing' : 'Capture next point',
        disabled: false,
        action: 'next',
        hint: null,
      }
    }
    case 5:
      return capturedPoints(state).length >= 3
        ? {
            label: `Finish with ${capturedPoints(state).length} points`,
            disabled: busy,
            action: 'finish',
            hint: null,
          }
        : {
            label: 'Capture point',
            disabled: busy,
            action: 'capture',
            hint: 'At least 3 points are needed.',
          }
    case 9:
      return {
        label: quick ? 'Apply correction' : 'Save & verify',
        disabled: busy || !state.design,
        action: 'save-verify',
        hint: state.design ? null : 'Design the correction first.',
      }
    case 10:
      return {
        label: state.verification ? 'Accept & finish' : 'Verify now',
        disabled: busy,
        action: state.verification ? 'accept' : 'verify',
        hint: null,
      }
    default:
      return {
        label: 'Continue',
        disabled: busy,
        action: 'next',
        hint: null,
      }
  }
}

export function stepContext(state: SurveyState): string {
  switch (state.stepIndex) {
    case 0:
      return `${BUDGET_BY_ID[state.draft.budget].label} measurement · ${BUDGET_BY_ID[state.draft.budget].points} points`
    case 1:
      return `${
        state.draft.micId === 'imported' && state.draft.importedMic
          ? state.draft.importedMic.model
          : 'No calibration file'
      } · ${state.draft.orientation}°`
    case 2:
      return state.busy === 'level'
        ? `Checking · ${Math.round(state.progress)}%`
        : state.level.state
    case 3:
      return `${state.draft.anchors.length} reference points`
    case 4: {
      const progress = budgetProgress(state)
      return `${progress.captured} of ${progress.budget} captured`
    }
    case 5:
      return `${capturedPoints(state).length} of ${BUDGET_BY_ID[state.draft.budget].points} points`
    case 6:
      return `${capturedPoints(state).length} points · ${activePoints(state).length} active`
    case 7:
      return `${state.draft.targetPreset} · ${state.draft.targetValues.bassDb.toFixed(1)} dB bass`
    case 8:
      return state.design
        ? `${state.design.bands} bands · ${state.design.latencyMs.toFixed(1)} ms`
        : 'Predicted · not saved'
    case 9:
      return `${state.draft.name || 'Studio room'} · ${capturedPoints(state).length} points`
    case 10:
      return state.verification
        ? `Point 1 of 3 · ${state.verification.outcome}`
        : state.busy === 'verify'
          ? `Point 1 of 3 · ${Math.round(state.progress)}%`
          : 'Not run'
    default:
      return ''
  }
}
