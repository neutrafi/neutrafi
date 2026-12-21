import { CircleAlert, Play } from 'lucide-react'
import { Button } from '@/components/ui/button'
import type { SurveyDraft } from '@/lib/survey'
import { CheckingAtSeat, SeatVerification } from '../steps/SeatVerification'
import { Panel } from '../steps/shared'
import { verifyOutcome, verificationPhase } from './verifyCopy'
import type { VerifyCheckState } from './useVerifyCheck'

export interface VerifySetupIssue {
  reason: string
  action: string
  run: () => void
}

export function VerifyCheckStep({
  draft,
  check,
  setupIssue,
  onMeasureAgain,
}: {
  draft: SurveyDraft
  check: VerifyCheckState
  setupIssue: VerifySetupIssue | null
  onMeasureAgain: () => void
}) {
  if (check.busy) {
    return <CheckingAtSeat progress={check.progress} onCancel={check.cancel} />
  }
  if (check.result) {
    const phase = verificationPhase(check.result)
    const outcome = verifyOutcome(phase, check.result)
    return (
      <SeatVerification
        draft={draft}
        verification={check.result}
        phase={phase}
        outcome={outcome}
        rows={[
          { label: 'Before', value: `${check.result.rmsBeforeDb.toFixed(1)} dB` },
          { label: 'After', value: `${check.result.rmsAfterDb.toFixed(1)} dB` },
        ]}
        note="Measured at the seat with the saved filter on."
        footer={
          <>
            <Button
              size="sm"
              variant="secondary"
              onClick={() => void check.run()}
              data-testid="verify-check-again"
            >
              Check again
            </Button>
            {phase === 'worse' && (
              <Button
                size="sm"
                variant="secondary"
                onClick={onMeasureAgain}
                data-testid="verify-measure-again"
              >
                Measure again
              </Button>
            )}
          </>
        }
      />
    )
  }
  return (
    <div className="space-y-4">
      {setupIssue && (
        <div
          role="alert"
          data-tone="warning"
          data-testid="verify-setup-issue"
          className="nf-notice flex flex-wrap items-center gap-2.5 px-3.5 py-2.5"
        >
          <CircleAlert
            className="h-4 w-4 shrink-0 text-[var(--nf-color-feedback-warning)]"
            aria-hidden="true"
          />
          <p className="flex-1 text-[12px] leading-[18px]">{setupIssue.reason}</p>
          <Button size="sm" variant="secondary" onClick={setupIssue.run}>
            {setupIssue.action}
          </Button>
        </div>
      )}
      {check.error && (
        <div
          role="alert"
          data-tone="warning"
          data-testid="verify-error"
          className="nf-notice flex flex-wrap items-center gap-2.5 px-3.5 py-2.5"
        >
          <CircleAlert
            className="h-4 w-4 shrink-0 text-[var(--nf-color-feedback-warning)]"
            aria-hidden="true"
          />
          <p className="flex-1 text-[12px] leading-[18px]">{check.error}</p>
          {check.needsNewMeasurement && (
            <Button size="sm" variant="secondary" onClick={onMeasureAgain}>
              Measure again
            </Button>
          )}
        </div>
      )}
      <div className="grid gap-4 lg:grid-cols-[minmax(0,0.9fr)_minmax(0,1.4fr)]">
        <Panel title="Check at your seat" right="Nothing is saved">
          <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
            One sweep plays through the saved filter at your main seat and compares the measured
            response with the target. The filter, recordings and saved measurement stay as they are.
          </p>
          {!check.blockersLoaded ? (
            <p className="nf-meta mt-3">Checking the audio path…</p>
          ) : check.blockers.length > 0 ? (
            <div
              role="alert"
              data-tone="warning"
              data-testid="verify-blockers"
              className="nf-notice mt-3 px-3.5 py-2.5"
            >
              <p className="text-[12px] font-semibold">Put these right before the check:</p>
              <ul className="mt-2 space-y-2">
                {check.blockers.map((blocker) => (
                  <li
                    key={blocker.kind}
                    className="flex flex-wrap items-center gap-2 text-[12px] leading-[18px]"
                  >
                    <span className="min-w-0 flex-1">{blocker.text}</span>
                    {blocker.action && blocker.label ? (
                      <Button
                        size="xs"
                        variant="secondary"
                        disabled={check.fixing !== null}
                        onClick={() => void check.fix(blocker)}
                        data-testid={`verify-fix-${blocker.kind}`}
                      >
                        {check.fixing === blocker.kind ? 'Working…' : blocker.label}
                      </Button>
                    ) : null}
                  </li>
                ))}
              </ul>
            </div>
          ) : (
            <p className="mt-3 flex items-center gap-1.5 text-[12px] text-[var(--nf-color-text-secondary)]">
              <Play className="h-3.5 w-3.5" aria-hidden="true" />
              Ready. Press Check to measure the seat.
            </p>
          )}
        </Panel>
        <Panel title="What the Check step measures" right={draft.seat || 'Main seat'}>
          <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
            Hold the mic at the seat where the room was measured. The sweep plays through the saved
            Correction and reports the measured deviation before and after against the target.
          </p>
        </Panel>
      </div>
    </div>
  )
}
