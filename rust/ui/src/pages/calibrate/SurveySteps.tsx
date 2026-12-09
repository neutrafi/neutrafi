import {
  MIN_SPOTS,
  STEP_INDEX,
  SURVEY_AREAS,
  SURVEY_STEPS,
  activePoints,
  capturedPoints,
  spotProgress,
  stopRule,
  type SurveyEngine,
  type SurveyState,
} from '@/lib/survey'
import { STRENGTH_PRESETS } from '@/lib/strength'
import { SetupStep } from './steps/SetupStep'
import { MicStep } from './steps/MicStep'
import { LevelStep } from './steps/LevelStep'
import { AnchorsStep } from './steps/AnchorsStep'
import { AreaStep } from './steps/AreaStep'
import { MeasureStep } from './steps/MeasureStep'
import { AnalysisStep } from './steps/AnalysisStep'
import { TargetStep } from './steps/TargetStep'
import { DesignStep } from './steps/DesignStep'
import { ListenStep } from './steps/ListenStep'
import { ApplyStep } from './steps/ApplyStep'
import { VerifyStep } from './steps/VerifyStep'

export function SurveyStepBody({
  state,
  engine,
  onCancel,
}: {
  state: SurveyState
  engine: SurveyEngine
  onCancel: () => void
}) {
  switch (state.stepIndex) {
    case STEP_INDEX.speakers:
      // Stand-in until the grille hold lands: today's reference points.
      return <AnchorsStep state={state} engine={engine} />
    case STEP_INDEX.levels:
      return <LevelStep state={state} engine={engine} />
    case STEP_INDEX.area:
      return <AreaStep state={state} engine={engine} />
    case STEP_INDEX.measure:
      return <MeasureStep state={state} engine={engine} onCancel={onCancel} />
    case STEP_INDEX.results:
      return <AnalysisStep state={state} engine={engine} />
    case STEP_INDEX.target:
      return <TargetStep state={state} engine={engine} />
    case STEP_INDEX.strength:
      return <DesignStep state={state} engine={engine} />
    case STEP_INDEX.listen:
      return <ListenStep state={state} engine={engine} />
    case STEP_INDEX.apply:
      return (
        <div className="space-y-4">
          <ApplyStep state={state} engine={engine} />
          {state.verification && <VerifyStep state={state} engine={engine} />}
        </div>
      )
    default:
      return (
        <div className="space-y-4">
          <SetupStep state={state} engine={engine} />
          {state.draft.setup.micSource !== 'phone' && <MicStep state={state} engine={engine} />}
        </div>
      )
  }
}

export function stepHeading(state: SurveyState): string {
  return SURVEY_STEPS[Math.min(Math.max(state.stepIndex, 0), SURVEY_STEPS.length - 1)].heading
}

/** Footer primary label/behaviour for the current step. */
export function primaryAction(state: SurveyState): {
  label: string
  disabled: boolean
  action: 'next' | 'capture' | 'finish' | 'save-verify' | 'accept' | 'verify'
  hint: string | null
} {
  const busy = state.busy !== null
  switch (state.stepIndex) {
    case STEP_INDEX.measure: {
      const stop = stopRule(state)
      if (stop.settled || stop.atCap) {
        return {
          label: 'Continue',
          disabled: busy || !stop.canStop,
          action: 'finish',
          hint: stop.canStop ? null : `Measure at least ${MIN_SPOTS} spots.`,
        }
      }
      return {
        label: 'Capture spot',
        disabled: busy,
        action: 'capture',
        hint: stop.canStop ? null : `Measure at least ${MIN_SPOTS} spots.`,
      }
    }
    case STEP_INDEX.apply:
      if (!state.savedProfile) {
        return {
          label: 'Save and check',
          disabled: busy || !state.design,
          action: 'save-verify',
          hint: state.design ? null : 'Design the correction first.',
        }
      }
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
    case STEP_INDEX.setup:
      return `${
        state.draft.micId === 'imported' && state.draft.importedMic
          ? state.draft.importedMic.model
          : 'No calibration file'
      } · ${state.draft.orientation}°`
    case STEP_INDEX.speakers:
      return `${state.draft.anchors.length} reference points`
    case STEP_INDEX.levels:
      return state.busy === 'level'
        ? `Checking · ${Math.round(state.progress)}%`
        : state.level.state
    case STEP_INDEX.area:
      return `${SURVEY_AREAS[state.draft.area].label} · up to ${spotProgress(state).planned} spots`
    case STEP_INDEX.measure: {
      const progress = spotProgress(state)
      return `${progress.captured} of ${progress.planned} spots`
    }
    case STEP_INDEX.results:
      return `${capturedPoints(state).length} spots · ${activePoints(state).length} active`
    case STEP_INDEX.target:
      return `${state.draft.targetPreset} · ${state.draft.targetValues.bassDb.toFixed(1)} dB bass`
    case STEP_INDEX.strength:
      return state.design
        ? `${STRENGTH_PRESETS[state.draft.correction.strength].label} · ${state.design.bands} bands`
        : `${STRENGTH_PRESETS[state.draft.correction.strength].label} · not designed`
    case STEP_INDEX.listen:
      return 'Preview only, not saved'
    case STEP_INDEX.apply:
      return state.verification
        ? `Seat · ${state.verification.outcome}`
        : state.busy === 'verify'
          ? `Verifying · ${Math.round(state.progress)}%`
          : `${state.draft.name || 'Studio room'} · ${capturedPoints(state).length} spots`
    default:
      return ''
  }
}
