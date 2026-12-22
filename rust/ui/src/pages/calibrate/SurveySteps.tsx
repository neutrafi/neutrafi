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
import { LEVEL_TONE } from '@/components/calibrate/LevelMeter'
import { STRENGTH_PRESETS } from '@/lib/strength'
import { roomPresetName } from '@/lib/roomTargets'
import { levelKey } from '@/lib/survey/surveyMic'
import { SetupStep } from './steps/SetupStep'
import { MicStep } from './steps/MicStep'
import { LevelStep } from './steps/LevelStep'
import { SpeakersStep } from './steps/SpeakersStep'
import { AreaStep } from './steps/AreaStep'
import { MeasureStep } from './steps/MeasureStep'
import { AnalysisStep } from './steps/AnalysisStep'
import { TargetStep } from './steps/TargetStep'
import { DesignStep } from './steps/DesignStep'
import { ListenStep } from './steps/ListenStep'
import { ApplyStep } from './steps/ApplyStep'

export function SurveyStepBody({
  state,
  engine,
  onCancel,
  onRefine,
  onPairPhone,
  measurementAvailable = true,
  onPhoneTakesChange,
}: {
  state: SurveyState
  engine: SurveyEngine
  onCancel: () => void
  onRefine?: () => void
  onPairPhone?: () => void
  measurementAvailable?: boolean
  /** Phone calibration takes are recorded but not saved yet. */
  onPhoneTakesChange?: (unsaved: boolean) => void
}) {
  switch (state.stepIndex) {
    case STEP_INDEX.speakers:
      // The grille hold finds the speakers; without live locating the step
      // falls back to a check the person drives.
      return <SpeakersStep state={state} engine={engine} />
    case STEP_INDEX.levels:
      return <LevelStep key={levelKey(state.draft.setup)} state={state} engine={engine} />
    case STEP_INDEX.area:
      return <AreaStep state={state} engine={engine} />
    case STEP_INDEX.measure:
      return (
        <MeasureStep state={state} engine={engine} onCancel={onCancel} onPairPhone={onPairPhone} />
      )
    case STEP_INDEX.results:
      return <AnalysisStep state={state} engine={engine} />
    case STEP_INDEX.target:
      return <TargetStep state={state} engine={engine} />
    case STEP_INDEX.strength:
      return <DesignStep state={state} engine={engine} />
    case STEP_INDEX.listen:
      return <ListenStep state={state} engine={engine} />
    case STEP_INDEX.apply:
      return <ApplyStep state={state} engine={engine} onRefine={onRefine} />
    default:
      return (
        <div className="space-y-4">
          <SetupStep
            state={state}
            engine={engine}
            measurementAvailable={measurementAvailable}
            onPhoneTakesChange={onPhoneTakesChange}
          />
          {state.draft.setup.micSource !== 'phone' && <MicStep state={state} engine={engine} />}
        </div>
      )
  }
}

export function stepHeading(state: SurveyState): string {
  if (state.stepIndex === STEP_INDEX.apply && state.accepted) return 'All set'
  return SURVEY_STEPS[Math.min(Math.max(state.stepIndex, 0), SURVEY_STEPS.length - 1)].heading
}

/** The footer's informational line, shown in the quiet tone when nothing blocks the step. */
/** The new filter is on once Apply has verified it; nothing is left to cancel. */
export function filterApplied(state: SurveyState): boolean {
  return state.stepIndex === STEP_INDEX.apply && Boolean(state.accepted || state.verification)
}

function draftNote(state: SurveyState): string {
  return state.draftSaveFailed
    ? 'Draft not saved. Keep this window open until the draft saves.'
    : 'Draft saved after every spot.'
}

export function footerNote(state: SurveyState): string {
  switch (state.stepIndex) {
    case STEP_INDEX.levels:
      return 'Stay at your main seat.'
    case STEP_INDEX.measure:
      return 'Hold still while it measures.'
    case STEP_INDEX.results:
      return 'Graphs show every spot the same weight.'
    case STEP_INDEX.target:
      return 'Switching targets never measures again.'
    case STEP_INDEX.listen:
      return 'Play some music you know well.'
    case STEP_INDEX.apply:
      return filterApplied(state) ? 'Room correction is on.' : draftNote(state)
    default:
      return draftNote(state)
  }
}

/**
 * Footer primary label/behaviour for the current step. `live` is true while
 * live locating runs, when measuring starts by itself and the footer only
 * moves on.
 */
export function primaryAction(
  state: SurveyState,
  live = false,
): {
  label: string
  disabled: boolean
  action: 'next' | 'capture' | 'finish' | 'save-verify' | 'accept' | 'verify' | 'done'
  hint: string | null
} {
  const busy = state.busy !== null
  switch (state.stepIndex) {
    case STEP_INDEX.setup:
      return { label: 'Confirm', disabled: busy, action: 'next', hint: null }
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
      if (live) {
        return {
          label: 'Continue',
          disabled: busy || !stop.canStop,
          action: 'finish',
          hint: stop.canStop ? null : `Measure at least ${MIN_SPOTS} spots.`,
        }
      }
      // A phone mic records only while the phone is in the survey.
      const noPhone = state.draft.setup.micSource === 'phone' && state.phone !== 'paired'
      return {
        label: 'Capture',
        disabled: busy || noPhone,
        action: 'capture',
        hint: noPhone
          ? 'Waiting for the phone to join.'
          : stop.canStop
            ? null
            : `Measure at least ${MIN_SPOTS} spots.`,
      }
    }
    case STEP_INDEX.listen: {
      const blindRunning = Boolean(state.blindTest && !state.blindTest.done)
      return {
        label: 'Apply',
        disabled: busy || blindRunning,
        action: 'next',
        hint: blindRunning ? 'Finish or stop the blind test to apply.' : null,
      }
    }
    case STEP_INDEX.apply:
      // Apply saves and checks on arrival; the button only moves on, or retries.
      if (state.accepted) return { label: 'Done', disabled: false, action: 'done', hint: null }
      if (state.verification || busy) {
        return { label: 'Continue', disabled: busy, action: 'accept', hint: null }
      }
      if (!state.savedProfile) {
        return {
          label: 'Save and check',
          disabled: !state.design,
          action: 'save-verify',
          hint: state.design ? null : 'Design the correction first.',
        }
      }
      return { label: 'Verify now', disabled: false, action: 'verify', hint: null }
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
      return 'Found automatically'
    case STEP_INDEX.speakers: {
      // The left speaker is found first, so the meta names the one in hand. Both
      // are chosen before the search starts, so it must not say they were found.
      const anchors = state.draft.anchors
      if (anchors.includes('left') && anchors.includes('right')) return 'Left and right'
      return anchors.includes('left') ? 'Right speaker' : 'Left speaker'
    }
    case STEP_INDEX.levels:
      return state.busy === 'level'
        ? `Checking · ${Math.round(state.progress)}%`
        : state.level
          ? LEVEL_TONE[state.level.state].label
          : 'Not checked yet'
    case STEP_INDEX.area:
      return `${SURVEY_AREAS[state.draft.area].label} · up to ${spotProgress(state).planned} spots`
    case STEP_INDEX.measure: {
      if (state.refine) return `Refine · ${state.refine.kept} spots kept`
      const progress = spotProgress(state)
      return `${progress.captured} of ${progress.planned} spots`
    }
    case STEP_INDEX.results:
      return `${capturedPoints(state).length} spots · ${activePoints(state).length} included`
    case STEP_INDEX.target:
      return state.draft.roomTarget.custom
        ? `Custom · based on ${roomPresetName(state.draft.roomTarget.preset)}`
        : roomPresetName(state.draft.roomTarget.preset)
    case STEP_INDEX.strength:
      return state.design
        ? `${STRENGTH_PRESETS[state.draft.correction.strength].label} · ${state.design.bands} bands`
        : `${STRENGTH_PRESETS[state.draft.correction.strength].label} · not designed`
    case STEP_INDEX.listen: {
      const blind = state.blindTest
      if (!blind) return 'Uses whatever is playing'
      return blind.done ? 'Blind test done' : `Blind test · round ${blind.round} of ${blind.rounds}`
    }
    case STEP_INDEX.apply:
      return state.draft.name || 'Studio room'
    default:
      return ''
  }
}
