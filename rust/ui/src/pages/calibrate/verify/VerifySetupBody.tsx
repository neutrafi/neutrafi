import type { SurveyEngine, SurveyState } from '@/lib/survey'
import { levelKey } from '@/lib/survey/surveyMic'
import { SetupStep } from '../steps/SetupStep'
import { LevelStep } from '../steps/LevelStep'

/** Verify Setup reuses the survey's setup fields and its level check. */
export function VerifySetupBody({
  state,
  engine,
  measurementAvailable,
  onPhoneTakesChange,
}: {
  state: SurveyState
  engine: SurveyEngine
  measurementAvailable: boolean
  onPhoneTakesChange?: (unsaved: boolean) => void
}) {
  return (
    <div className="space-y-4">
      <SetupStep
        state={state}
        engine={engine}
        measurementAvailable={measurementAvailable}
        onPhoneTakesChange={onPhoneTakesChange}
      />
      {measurementAvailable && (
        <LevelStep key={levelKey(state.draft.setup)} state={state} engine={engine} />
      )}
    </div>
  )
}
