import { type StepProps } from './shared'
import { Info } from 'lucide-react'
import { RoomMap } from '@/components/calibrate/RoomMap'
import { SURVEY_AREAS, capturedPoints, makePoints, type SurveyArea } from '@/lib/survey'

/* ------------------------------------------------------------------ */
/* Area — where the person listens; it sets the planned spots          */
/* ------------------------------------------------------------------ */

export function AreaStep({ state, engine }: StepProps) {
  const locked = capturedPoints(state).length > 0
  return (
    <div>
      <div className="grid gap-4 md:grid-cols-2" role="group" aria-label="Listening area">
        {(Object.keys(SURVEY_AREAS) as SurveyArea[]).map((area) => {
          const selected = state.draft.area === area
          const points = selected ? state.draft.points : makePoints(area)
          return (
            <button
              key={area}
              type="button"
              aria-pressed={selected}
              data-selected={selected}
              data-testid={`survey-area-${area}`}
              disabled={locked || state.busy !== null}
              onClick={() => engine.setArea(area)}
              className="nf-tile flex flex-col !rounded-[22px] p-5 text-left disabled:cursor-not-allowed"
            >
              <span className="flex items-start gap-3">
                <span aria-hidden="true" className="nf-radio mt-1" data-checked={selected}>
                  {selected && <span className="h-1.5 w-1.5 rounded-full bg-current" />}
                </span>
                <span className="min-w-0">
                  <span className="block text-[17px] font-semibold leading-6">
                    {SURVEY_AREAS[area].label}
                  </span>
                  <span className="mt-1 block text-[12.5px] leading-[18px] text-[var(--nf-color-text-secondary)]">
                    {SURVEY_AREAS[area].summary}
                  </span>
                </span>
              </span>
              <span className="mt-4 block" aria-hidden="true">
                <RoomMap
                  points={points}
                  suggested={points[0] ?? null}
                  area={area}
                  upcoming={8}
                  compact
                  legend={false}
                />
              </span>
            </button>
          )
        })}
      </div>
      <p className="mt-4 flex items-center gap-2 text-[12.5px] font-medium">
        <Info
          className="h-4 w-4 shrink-0 text-[var(--nf-color-feedback-info)]"
          aria-hidden="true"
        />
        Either way, the first spot is your seat.
      </p>
      {locked && (
        <p className="mt-1 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
          The area is fixed once a spot is measured. Start over to change it.
        </p>
      )}
    </div>
  )
}
