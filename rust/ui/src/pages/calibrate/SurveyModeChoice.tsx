import { ChevronLeft, Gauge, SlidersHorizontal } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { SURVEY_FLOWS, type SurveyFlow } from '@/lib/survey'

interface SurveyModeChoiceProps {
  onChoose: (flow: SurveyFlow) => void
  onBack: () => void
}

const CARDS: ReadonlyArray<{
  flow: SurveyFlow
  title: string
  badge?: string
  points: string[]
  icon: typeof Gauge
}> = [
  {
    flow: 'quick',
    title: 'Quick',
    badge: 'Recommended for most people',
    icon: Gauge,
    points: [
      'Measures your seat, then a little left and right',
      'Uses your current target and safe limits automatically',
      'One review with before and after, then one Apply',
    ],
  },
  {
    flow: 'detailed',
    title: 'Detailed',
    icon: SlidersHorizontal,
    points: [
      'Choose how many positions to measure, up to 15',
      'Pick reference points, the target and the design limits',
      'Check every step before it is applied',
    ],
  },
]

/** First screen after "New measurement": choose Quick or Detailed (decision 18). */
export function SurveyModeChoice({ onChoose, onBack }: SurveyModeChoiceProps) {
  return (
    <div className="flex min-h-[calc(100vh-52px)] flex-col" data-testid="survey-mode-choice">
      <div className="flex items-center gap-3 px-5 pt-3">
        <Button variant="secondary" size="sm" onClick={onBack}>
          <ChevronLeft className="h-3.5 w-3.5" aria-hidden="true" />
          Calibrate
        </Button>
        <p className="text-[13px] font-semibold leading-[18px]">New measurement</p>
      </div>
      <div className="flex-1 px-5 py-8">
        <div className="mx-auto w-full max-w-[860px]">
          <h1 className="font-display text-[22px] font-semibold leading-7 tracking-[-0.02em]">
            How much do you want to do?
          </h1>
          <p className="mt-1.5 max-w-[62ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
            Both modes measure your room with the same engine. Quick keeps the choices to a minimum;
            Detailed lets you decide each step.
          </p>
          <div
            role="group"
            aria-label="Measurement mode"
            className="mt-5 grid gap-4 sm:grid-cols-2"
          >
            {CARDS.map((card) => {
              const info = SURVEY_FLOWS[card.flow]
              const Icon = card.icon
              const recommended = card.flow === 'quick'
              return (
                <button
                  key={card.flow}
                  type="button"
                  onClick={() => onChoose(card.flow)}
                  data-testid={`survey-mode-${card.flow}`}
                  data-selected={recommended}
                  className="nf-tile flex flex-col !rounded-card p-5 text-left"
                >
                  <span className="flex items-center gap-2">
                    <Icon
                      className="h-4 w-4 text-[var(--nf-color-text-secondary)]"
                      aria-hidden="true"
                    />
                    <span className="text-[16px] font-semibold">{card.title}</span>
                    {card.badge && (
                      <span className="rounded-full bg-[color-mix(in_srgb,var(--accent)_18%,transparent)] px-2 py-0.5 text-[10.5px] font-bold text-[var(--nf-accent-ink)]">
                        {card.badge}
                      </span>
                    )}
                  </span>
                  <span className="mt-2 text-[12px] font-medium tabular-nums text-[var(--nf-color-text-primary)]">
                    {info.positions} positions · about {info.minutes} minutes
                  </span>
                  <ul className="mt-3 space-y-1.5 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
                    {card.points.map((point) => (
                      <li key={point}>{point}</li>
                    ))}
                  </ul>
                  <span className="mt-4 text-[12px] font-semibold text-[var(--nf-accent-ink)]">
                    Start {card.title.toLowerCase()} measurement
                  </span>
                </button>
              )
            })}
          </div>
        </div>
      </div>
    </div>
  )
}
