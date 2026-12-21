import { Smartphone } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'
import type { SurveyState } from '@/lib/survey'

/** The phone-as-microphone status row and its Pair phone button. */
export function SurveyPhoneTile({
  state,
  phoneSessionError,
  onPair,
}: {
  state: SurveyState
  phoneSessionError: string | null
  onPair: () => void
}) {
  return (
    <div className="mt-4 space-y-2">
      <div
        className="nf-tile flex flex-wrap items-center justify-between gap-3 px-4 py-3"
        data-testid="phone-mic-status"
        data-state={state.phone}
      >
        <div className="flex items-center gap-3">
          <Smartphone
            className={cn(
              'h-4 w-4 shrink-0',
              state.phone === 'failed'
                ? 'text-[var(--nf-color-feedback-warning)]'
                : 'text-[var(--nf-color-text-secondary)]',
            )}
            aria-hidden="true"
          />
          <div role="status">
            <p className="text-[12px] font-medium">
              {phoneSessionError
                ? 'Phone measurement not started'
                : state.phone === 'paired'
                  ? 'Phone connected'
                  : state.phone === 'failed'
                    ? 'Phone disconnected'
                    : 'Waiting for your phone'}
            </p>
            <p className="text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
              {phoneSessionError ??
                (state.phone === 'paired'
                  ? 'The phone is the measurement microphone. Local network only.'
                  : state.phone === 'failed'
                    ? 'Measured spots are saved. Open Neutrafi Remote on the phone to rejoin; measuring continues when it is back.'
                    : 'A paired phone joins from Neutrafi Remote. A new phone needs the code.')}
            </p>
          </div>
        </div>
        {state.phone !== 'paired' ? (
          <Button variant="secondary" size="sm" onClick={onPair}>
            <Smartphone className="h-3.5 w-3.5" aria-hidden="true" />
            Pair phone
          </Button>
        ) : null}
      </div>
    </div>
  )
}
