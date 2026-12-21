import type { ReactNode } from 'react'
import { AlertTriangle, CircleAlert, Check } from 'lucide-react'
import { ResponseCurve } from '@/components/ResponseCurve'
import { Button } from '@/components/ui/button'
import { curveSummary, type SurveyDraft, type VerificationResult } from '@/lib/survey'
import type { SeatOutcome } from '@/lib/applyOutcome'
import { Panel, KV, ProgressBar, SeriesLegend } from './shared'

const GRID = 'grid gap-4 lg:grid-cols-[minmax(0,0.9fr)_minmax(0,1.4fr)]'

export function SeatVerification({
  draft,
  verification,
  phase,
  outcome,
  rows,
  note,
  children,
  footer,
}: {
  draft: SurveyDraft
  verification: VerificationResult
  phase: 'verified' | 'marginal' | 'failed' | 'worse'
  outcome: SeatOutcome
  rows?: Array<{ label: string; value: string }>
  note?: string
  children?: ReactNode
  footer?: ReactNode
}) {
  const Icon =
    outcome.tone === 'live' ? Check : outcome.tone === 'warning' ? AlertTriangle : CircleAlert
  return (
    <div className={GRID}>
      <Panel title="Result">
        <div data-testid="verification-outcome">
          <span className="nf-badge" data-tone={outcome.tone}>
            <Icon className="h-3 w-3" aria-hidden="true" />
            {outcome.pill}
          </span>
          {phase === 'verified' ? (
            <p className="mt-2 flex flex-wrap items-baseline gap-1.5">
              <span className="font-display text-[28px] font-semibold leading-8 tabular-nums">
                {verification.rmsAfterDb.toFixed(1)} dB
              </span>
              <span className="text-[11px] text-[var(--nf-color-text-secondary)]">
                from target at your seat
              </span>
            </p>
          ) : (
            <>
              <h3 className="mt-2 text-[13px] font-semibold leading-5">{outcome.title}</h3>
              <p className="mt-1 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
                {outcome.body}
              </p>
            </>
          )}
        </div>
        {children}
        {rows && rows.length > 0 && (
          <dl className="mt-3">
            {rows.map((row) => (
              <KV key={row.label} label={row.label} value={row.value} />
            ))}
          </dl>
        )}
        {note ? (
          <p
            className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]"
            data-testid="verification-measured"
          >
            {note}
          </p>
        ) : null}
        {footer ? <div className="mt-3 flex flex-wrap gap-2">{footer}</div> : null}
      </Panel>
      <SeatGraph draft={draft} verification={verification} />
    </div>
  )
}

export function SeatGraph({
  draft,
  verification,
}: {
  draft: SurveyDraft
  verification: VerificationResult
}) {
  const curves = verification.curves
  const hasCurves =
    Boolean(curves && curves.before.length > 0 && curves.after.length > 0)
  const channels = curves?.channels
  const hasChannels = Boolean(channels?.left || channels?.right)
  return (
    <Panel title="At your seat" right="Before · after · target">
      {hasCurves && hasChannels ? (
        <div className="grid gap-3 md:grid-cols-2" data-testid="verification-channels">
          {(draft.setup.channelMode === 'both'
            ? ([['Summed', channels?.left]] as const)
            : ([
                ['Left', channels?.left],
                ['Right', channels?.right],
              ] as const)
          ).map(([label, channel]) =>
            channel ? (
              <div key={label}>
                <p className="mb-1 font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
                  {label}
                </p>
                <ResponseCurve
                  measured={channel.before}
                  target={channel.target}
                  response={channel.after}
                  height={206}
                  showLegend={false}
                  ariaLabel={`${label} response at your seat before, after and target`}
                />
              </div>
            ) : null,
          )}
        </div>
      ) : hasCurves ? (
        <ResponseCurve
          measured={curves!.before}
          target={curves!.target}
          response={curves!.after}
          height={286}
          summary={curveSummary(curves!.after)}
          showLegend={false}
          ariaLabel="Response at your seat before, after and target"
        />
      ) : (
        <div
          className="nf-well flex h-[160px] items-center justify-center px-4 text-center text-[12px] text-[var(--nf-color-text-secondary)]"
          data-testid="verification-curves-missing"
        >
          No measured curves for this result.
        </div>
      )}
      <SeriesLegend
        items={[
          { label: 'Before', colour: 'var(--nf-color-chart-series-measured)', dashed: true },
          { label: 'Target', colour: 'var(--nf-color-chart-series-target)', dashed: true },
          { label: 'After', colour: 'var(--nf-color-chart-series-corrected)' },
        ]}
      />
    </Panel>
  )
}

export function CheckingAtSeat({
  progress,
  onCancel,
  filter = 'saved',
}: {
  progress: number
  onCancel?: () => void
  filter?: 'saved' | 'new'
}) {
  return (
    <div className={GRID}>
      <Panel title="Checking at your seat" right="One sweep">
        <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
          Hold the mic at your main seat. One sweep plays through the {filter} filter.
        </p>
        <div className="mt-3">
          <ProgressBar value={progress} label="Verification progress" />
        </div>
        <p className="mt-2 font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
          {Math.round(progress)}% · do not move the mic
        </p>
        {onCancel && (
          <Button variant="secondary" size="sm" className="mt-3" onClick={onCancel}>
            Cancel check
          </Button>
        )}
      </Panel>
    </div>
  )
}
