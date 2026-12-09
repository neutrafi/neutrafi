import { Panel, type StepProps } from './shared'
import { RoomMap } from '@/components/calibrate/RoomMap'
import {
  MAX_SPOTS,
  MIN_SPOTS,
  SURVEY_AREAS,
  capturedPoints,
  suggestedPoint,
  type SurveyArea,
} from '@/lib/survey'

/* ------------------------------------------------------------------ */
/* Area — where the person listens; it sets the planned spots          */
/* ------------------------------------------------------------------ */

export function AreaStep({ state, engine }: StepProps) {
  const locked = capturedPoints(state).length > 0
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,0.9fr)_minmax(0,1.7fr)]">
      <Panel title="Listening area" right={locked ? 'fixed' : 'choose one'}>
        <div className="grid gap-3" role="group" aria-label="Listening area">
          {(Object.keys(SURVEY_AREAS) as SurveyArea[]).map((area) => {
            const selected = state.draft.area === area
            return (
              <button
                key={area}
                type="button"
                aria-pressed={selected}
                data-selected={selected}
                data-testid={`survey-area-${area}`}
                disabled={locked || state.busy !== null}
                onClick={() => engine.setArea(area)}
                className="nf-tile flex flex-col !rounded-card p-4 text-left disabled:cursor-not-allowed"
              >
                <span className="text-[14px] font-semibold">{SURVEY_AREAS[area].label}</span>
                <span className="mt-1 text-[12px] leading-[17px] text-[var(--nf-color-text-secondary)]">
                  {SURVEY_AREAS[area].summary}
                </span>
              </button>
            )
          })}
        </div>
        <p className="mt-3 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
          The seat comes first. You can stop after {MIN_SPOTS} spots, and the survey stops at{' '}
          {MAX_SPOTS}.
        </p>
        {state.draft.area === 'seat' && (
          <p className="mt-1 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
            Keep the mic near ear height. Raise or lower it by about 10 cm between spots.
          </p>
        )}
        {locked && (
          <p className="mt-1 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
            The area is fixed once a spot is measured. Start over to change it.
          </p>
        )}
      </Panel>

      <Panel title="Planned spots" right={`up to ${state.draft.points.length}`}>
        <RoomMap
          points={state.draft.points}
          suggested={suggestedPoint(state)}
          ariaLabel="Top-down room map with the planned spots"
        />
      </Panel>
    </div>
  )
}
