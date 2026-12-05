import { Check } from 'lucide-react'
import { phaseIndexFor, surveyPhases, type SurveyFlow } from '@/lib/survey'
import { cn } from '@/lib/utils'

/**
 * Coarse progress for the survey: four phases in Quick, five in Detailed.
 * It is a status display, not navigation; Detailed keeps the full step rail
 * for jumping back.
 */
export function SurveyPhases({ flow, stepIndex }: { flow: SurveyFlow; stepIndex: number }) {
  const phases = surveyPhases(flow)
  const current = phaseIndexFor(flow, stepIndex)
  return (
    <nav aria-label="Measurement phases" data-testid="survey-phases">
      <ol className="flex flex-wrap items-center gap-x-1 gap-y-1">
        {phases.map((phase, index) => {
          const active = index === current
          const done = index < current
          return (
            <li
              key={phase.id}
              aria-current={active ? 'step' : undefined}
              data-testid={`survey-phase-${phase.id}`}
              data-state={active ? 'current' : done ? 'done' : 'todo'}
              className="flex items-center gap-1"
            >
              {index > 0 && (
                <span
                  aria-hidden="true"
                  className={cn(
                    'mr-1 h-px w-4 sm:w-10',
                    index <= current ? 'bg-[var(--accent)]' : 'bg-[var(--nf-color-border-default)]',
                  )}
                />
              )}
              <span
                className={cn(
                  'inline-flex items-center gap-2 rounded-full py-1 pl-1 pr-3 text-[12px] font-medium',
                  active
                    ? 'nf-control font-semibold text-[var(--nf-color-text-primary)]'
                    : done
                      ? 'text-[var(--nf-color-text-secondary)]'
                      : 'text-[var(--nf-color-text-tertiary)]',
                )}
              >
                <span
                  aria-hidden="true"
                  className="nf-step-badge"
                  data-state={active ? 'current' : done ? 'done' : 'todo'}
                >
                  {done ? <Check className="h-3 w-3" strokeWidth={3} /> : index + 1}
                </span>
                {phase.label}
                <span className="sr-only">
                  {active ? ', current phase' : done ? ', complete' : ''}
                </span>
              </span>
            </li>
          )
        })}
      </ol>
    </nav>
  )
}
