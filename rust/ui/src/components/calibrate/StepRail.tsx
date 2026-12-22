import { useEffect, useRef, type KeyboardEvent } from 'react'
import { Check } from 'lucide-react'
import { SURVEY_STEPS } from '@/lib/survey'
import { cn } from '@/lib/utils'

interface StepRailProps {
  currentIndex: number
  maxVisitedIndex: number
  onSelect: (index: number) => void
  busy?: boolean
}

/**
 * The 11-step survey rail. It is a roving-tabindex group: arrows move between
 * the steps that have been visited, Home/End jump to the ends, and the current
 * step is announced with `aria-current="step"`.
 */
export function StepRail({ currentIndex, maxVisitedIndex, onSelect, busy = false }: StepRailProps) {
  const refs = useRef<Array<HTMLButtonElement | null>>([])
  // Sideways only: scrollIntoView would move the page as well.
  useEffect(() => {
    const step = refs.current[currentIndex]
    const rail = step?.closest('ol')
    if (!step || !rail) return
    const at = step.getBoundingClientRect()
    const view = rail.getBoundingClientRect()
    rail.scrollLeft += Math.min(0, at.left - view.left) + Math.max(0, at.right - view.right)
  }, [currentIndex])
  const lastReachable = Math.min(maxVisitedIndex, SURVEY_STEPS.length - 1)

  const focusAndSelect = (index: number) => {
    const next = Math.min(lastReachable, Math.max(0, index))
    onSelect(next)
    refs.current[next]?.focus()
  }

  const onKeyDown = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    switch (event.key) {
      case 'ArrowRight':
      case 'ArrowDown':
        event.preventDefault()
        focusAndSelect(Math.min(lastReachable, index + 1))
        break
      case 'ArrowLeft':
      case 'ArrowUp':
        event.preventDefault()
        focusAndSelect(Math.max(0, index - 1))
        break
      case 'Home':
        event.preventDefault()
        focusAndSelect(0)
        break
      case 'End':
        event.preventDefault()
        focusAndSelect(lastReachable)
        break
      default:
        break
    }
  }

  return (
    <nav aria-label="Measurement steps" className="min-w-0">
      <ol className="flex items-center gap-0 overflow-x-auto pb-1" data-testid="survey-step-rail">
        {SURVEY_STEPS.map((step, index) => {
          const current = index === currentIndex
          const complete = index < currentIndex
          const reachable = index <= lastReachable && !busy
          return (
            <li key={step.id} className="flex shrink-0 items-center">
              {index > 0 && (
                <span
                  className={cn(
                    'mx-0.5 h-px w-2 shrink-0 sm:w-3',
                    index <= currentIndex
                      ? 'bg-[var(--accent)]'
                      : 'bg-[var(--nf-color-border-default)]',
                  )}
                  aria-hidden="true"
                />
              )}
              <button
                ref={(node) => {
                  refs.current[index] = node
                }}
                type="button"
                aria-current={current ? 'step' : undefined}
                aria-label={`Step ${index + 1} of ${SURVEY_STEPS.length}: ${step.label}${
                  complete ? ', complete' : ''
                }`}
                tabIndex={current ? 0 : -1}
                disabled={!reachable && !current}
                title={!reachable && !current ? 'Finish the steps before it first.' : undefined}
                onClick={() => onSelect(index)}
                onKeyDown={(event) => onKeyDown(event, index)}
                className={cn(
                  'group flex shrink-0 items-center gap-1.5 rounded-full py-1 pl-1 pr-2.5 text-left transition-colors',
                  current
                    ? 'nf-control text-[var(--nf-color-text-primary)]'
                    : complete
                      ? 'text-[var(--nf-color-text-secondary)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]'
                      : 'text-[var(--nf-color-text-tertiary)]',
                  !reachable && !current && 'cursor-not-allowed opacity-55',
                )}
              >
                <span
                  className="nf-step-badge !h-[18px] !w-[18px] !text-[10px]"
                  data-state={current ? 'current' : complete ? 'done' : 'todo'}
                  aria-hidden="true"
                >
                  {complete ? <Check className="h-2.5 w-2.5" strokeWidth={3} /> : index + 1}
                </span>
                <span
                  className={cn(
                    'whitespace-nowrap text-[11px] font-medium',
                    current && 'font-semibold',
                  )}
                >
                  {step.label}
                </span>
              </button>
            </li>
          )
        })}
      </ol>
    </nav>
  )
}
