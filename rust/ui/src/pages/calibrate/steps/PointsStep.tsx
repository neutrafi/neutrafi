import { Panel, KV, ProgressBar, type StepProps } from './shared'
import { Smartphone } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { RoomMap } from '@/components/calibrate/RoomMap'
import { budgetProgress, suggestedPoint, suggestionCopy } from '@/lib/survey'

/* ------------------------------------------------------------------ */
/* Step 5 — Sample points                                             */
/* ------------------------------------------------------------------ */

export function PointsStep({
  state,
  engine,
  onOpenPhone,
}: StepProps & { onOpenPhone: () => void }) {
  const progress = budgetProgress(state)
  const complete = progress.captured >= progress.budget
  const suggestion = suggestionCopy(state)
  const nextPoint = suggestedPoint(state)
  const heat = state.draft.points
    .filter((point) => !point.captured)
    .slice(0, 4)
    .map((point) => ({ x: point.x, y: point.y, radius: 0.55 }))
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1.7fr)_minmax(0,0.9fr)]">
      <Panel
        title="Room map (top-down)"
        right={`${progress.captured} of ${progress.budget} captured`}
      >
        <RoomMap points={state.draft.points} suggested={nextPoint} heat={heat} />
        <div className="mt-2 flex flex-wrap items-center justify-between gap-2 border-t border-[var(--nf-color-border-subtle)] pt-2 font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
          <span>
            {progress.captured} of {progress.budget} points captured
          </span>
          <span>Heat is predicted field uncertainty, not loudness.</span>
        </div>
      </Panel>

      <div className="flex flex-col gap-4">
        <Panel
          title={complete ? 'Coverage is enough' : 'Next point'}
          right={complete ? 'Ready' : 'Suggested'}
        >
          <p className="text-[14px] font-semibold leading-5">{suggestion.title}</p>
          <p className="mt-1 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
            {suggestion.reason}
          </p>
          <div className="mt-3 flex flex-col gap-1.5">
            <Button size="sm" onClick={() => engine.next()} disabled={complete}>
              {progress.captured === 0 ? 'Capture here' : 'Capture next point'}
            </Button>
            <Button variant="ghost" size="sm" onClick={onOpenPhone}>
              <Smartphone className="h-3.5 w-3.5" aria-hidden="true" />
              Continue on phone
            </Button>
          </div>
        </Panel>

        <Panel title="Coverage" right={`${progress.captured} of ${progress.budget}`}>
          <ProgressBar value={progress.percent} label="Sample point coverage" tone="live" />
          <dl className="mt-2">
            <KV label="Captured" value={`${progress.captured} of ${progress.budget}`} />
            <KV label="Position" value={state.draft.anchors.length >= 3 ? '3-D' : '2-D'} />
            <KV
              label="Skipped"
              value={`${state.draft.points.filter((point) => point.skipped).length} points`}
            />
          </dl>
        </Panel>
      </div>
    </div>
  )
}
