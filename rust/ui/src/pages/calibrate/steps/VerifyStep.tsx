import { Panel, KV, ProgressBar, SeriesLegend, type StepProps } from './shared'
import { AlertTriangle, Check, CircleAlert, RotateCcw } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { ResponseCurve } from '@/components/ResponseCurve'
import { mockRoomCurve } from '@/lib/survey'

/* ------------------------------------------------------------------ */
/* Step 11 — Verify                                                   */
/* ------------------------------------------------------------------ */

export function VerifyStep({ state, engine }: StepProps) {
  const busy = state.busy === 'verify'
  const result = state.verification
  const curves = result?.curves
  const tone = result
    ? result.outcome === 'pass'
      ? {
          color: 'var(--nf-color-feedback-live)',
          label: 'Verified',
        }
      : result.outcome === 'marginal'
        ? {
            color: 'var(--nf-color-feedback-warning)',
            label: 'Marginal',
          }
        : {
            color: 'var(--nf-color-feedback-danger)',
            label: 'Failed',
          }
    : {
        color: 'var(--nf-accent-ink)',
        label: 'Measuring',
      }
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,0.9fr)_minmax(0,1.4fr)]">
      <Panel title="Result" right={busy ? 'in progress' : 'held-out point'}>
        <div className="flex flex-wrap items-center gap-2">
          <span
            className="nf-badge !text-[11px]"
            style={{ ['--nf-badge-tone' as string]: tone.color }}
            data-testid="verification-outcome"
          >
            <span className="nf-badge-dot" aria-hidden="true" />
            {tone.label}
          </span>
          <span className="ml-auto font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
            {busy ? `${Math.round(state.progress)}%` : result ? '1 point · measured' : 'not run'}
          </span>
        </div>
        <div className="mt-2 flex items-baseline gap-2">
          <span
            className="font-mono text-[30px] font-medium tabular-nums"
            style={{ color: result ? tone.color : 'var(--nf-color-text-tertiary)' }}
          >
            {busy ? '—' : result ? result.rmsAfterDb.toFixed(1) : '—'}
          </span>
          <span className="font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">dB RMS</span>
          <span className="ml-auto font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
            {result ? `was ${result.rmsBeforeDb.toFixed(2)} dB` : 'held-out point'} · 100–300 Hz
          </span>
        </div>
        <dl className="mt-2">
          {(result?.rows ?? []).map((row) => (
            <KV key={row.label} label={row.label} value={`${row.before} → ${row.after}`} />
          ))}
          {!result && (
            <>
              <KV label="Spatial variance" value="—" />
              <KV label="RT60" value="—" />
              <KV label="Latency" value="—" />
              <KV label="Clipping" value="—" />
            </>
          )}
        </dl>
        {busy && (
          <div className="mt-3">
            <ProgressBar value={state.progress} label="Verification progress" />
            <p className="mt-1 font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
              Seat point · one sweep with the correction active
            </p>
          </div>
        )}
        {result && (
          <p
            className="nf-notice mt-3 flex items-start gap-1.5 px-3 py-2 text-[11px] leading-4"
            style={{ ['--nf-tone' as string]: tone.color }}
          >
            {result.outcome === 'pass' ? (
              <Check className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
            ) : result.outcome === 'marginal' ? (
              <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
            ) : (
              <CircleAlert className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
            )}
            {result.note}
          </p>
        )}
        {curves && (
          <p
            className="mt-2 font-mono text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]"
            data-testid="verification-measured"
          >
            Correction stayed on during this sweep. After is the measured response, not the
            prediction.
          </p>
        )}
        <div className="mt-3 flex flex-wrap gap-2">
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void engine.verify()}
            disabled={busy}
          >
            <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
            Re-run
          </Button>
          <Button variant="ghost" size="sm">
            Report
          </Button>
        </div>
      </Panel>

      <Panel title="Response overlay" right="before · after · target">
        {curves?.channels?.left || curves?.channels?.right ? (
          <div className="grid gap-3 md:grid-cols-2" data-testid="verification-channels">
            {(state.draft.setup.channelMode === 'both'
              ? ([['Summed', curves?.channels?.left]] as const)
              : ([
                  ['Left', curves?.channels?.left],
                  ['Right', curves?.channels?.right],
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
                    ariaLabel={`${label} verification response before, after and target`}
                  />
                </div>
              ) : null,
            )}
          </div>
        ) : (
          <ResponseCurve
            measured={curves?.before ?? mockRoomCurve('before', state.draft.targetValues)}
            target={curves?.target ?? mockRoomCurve('target', state.draft.targetValues)}
            response={
              curves?.after ??
              (result?.outcome === 'fail'
                ? mockRoomCurve('before', state.draft.targetValues)
                : mockRoomCurve('after', state.draft.targetValues))
            }
            height={286}
            showLegend={false}
            ariaLabel="Verification response before, after and target"
          />
        )}
        <SeriesLegend
          items={[
            { label: 'before', colour: 'var(--nf-color-chart-series-measured)', dashed: true },
            { label: 'target', colour: 'var(--nf-color-chart-series-target)', dashed: true },
            { label: 'after', colour: 'var(--nf-color-chart-series-corrected)' },
          ]}
        />
        <p className="mt-2 font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
          {curves
            ? 'Measured at the seat with the correction active. Chart units dB · 1/6 oct · 20 Hz – 20 kHz.'
            : 'Same output, same microphone, 41 minutes after design. Chart units dB · 1/3 oct · 20 Hz – 20 kHz.'}
        </p>
      </Panel>
    </div>
  )
}
