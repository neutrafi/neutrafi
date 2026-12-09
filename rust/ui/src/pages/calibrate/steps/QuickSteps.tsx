import { Panel, KV, ProgressBar, Details, SeriesLegend, type StepProps } from './shared'
import { Button } from '@/components/ui/button'
import { ResponseCurve } from '@/components/ResponseCurve'
import { capturedPoints, mockRoomCurve } from '@/lib/survey'

/* ------------------------------------------------------------------ */
/* Quick mode — automatic analysis and design, then one review        */
/* ------------------------------------------------------------------ */

export function QuickWorkingStep({ state, engine }: StepProps) {
  const busy = state.busy
  const label =
    busy === 'design'
      ? 'Designing the correction'
      : busy === 'analysis'
        ? 'Analysing your measurements'
        : 'Preparing the review'
  return (
    <Panel title={label} right={`${capturedPoints(state).length} positions`}>
      <div role="status" aria-live="polite">
        <p className="text-[11px] text-[var(--nf-color-text-secondary)]">
          Quick mode uses your current target and safe limits. This takes a few seconds.
        </p>
        <div className="mt-3">
          <ProgressBar value={state.progress} label={`${label} progress`} />
        </div>
      </div>
      {busy === null && (
        <div className="mt-3 flex flex-wrap items-center gap-2">
          <p className="text-[11px] text-[var(--nf-color-feedback-warning)]">
            The review did not finish.
          </p>
          <Button
            size="sm"
            variant="secondary"
            onClick={() => void (state.analysis ? engine.designCorrection() : engine.analyze())}
          >
            Try again
          </Button>
        </div>
      )}
    </Panel>
  )
}

export function QuickReviewStep({ state, engine }: StepProps) {
  const design = state.design
  const room = design?.room
  const target = state.draft.targetPreset === 'preference' ? 'Preference' : state.draft.targetPreset
  const rows: Array<[string, string]> = [
    ['Profile', state.draft.name || 'Studio room'],
    ['Output', `${state.draft.setup.output} · 48 kHz`],
    ['Target', `${target} · ${state.draft.targetValues.bassDb.toFixed(1)} dB bass`],
    ['Filter', design ? `${design.bands} bands · IIR · ${design.latencyMs.toFixed(1)} ms` : '—'],
    ['Correction', design ? `${design.amount}% · max +${design.maxBoostDb.toFixed(1)} dB` : '—'],
    ['Safety', design ? `${design.safetyGainDb.toFixed(1)} dB static · limiter on` : '—'],
    ['Measurements', `${capturedPoints(state).length} positions`],
  ]
  return (
    <div className="space-y-4">
      <Panel
        title="Before and after"
        right={
          design ? `${design.bands} bands · ${design.latencyMs.toFixed(1)} ms` : 'not designed'
        }
      >
        <ResponseCurve
          measured={design?.before ?? mockRoomCurve('before', state.draft.targetValues)}
          target={design?.target ?? mockRoomCurve('target', state.draft.targetValues)}
          response={design?.after ?? []}
          height={224}
          showLegend={false}
          ariaLabel="Predicted response before and after correction against the target"
        />
        <SeriesLegend
          items={[
            { label: 'before', colour: 'var(--nf-color-chart-series-measured)', dashed: true },
            { label: 'target', colour: 'var(--nf-color-chart-series-target)', dashed: true },
            { label: 'after', colour: 'var(--nf-color-chart-series-corrected)' },
          ]}
        />
        <dl className="mt-3 grid gap-x-6 sm:grid-cols-2" data-testid="quick-review-summary">
          {room ? (
            <KV
              label="Deviation 20–200 Hz"
              value={`${room.deviationBefore.rms20To200Db.toFixed(1)} → ${room.deviationAfter.rms20To200Db.toFixed(1)} dB`}
            />
          ) : (
            <KV label="Bands" value={design ? `${design.bands}` : '—'} />
          )}
          <KV label="Latency" value={design ? `${design.latencyMs.toFixed(1)} ms` : '—'} />
        </dl>
        <p className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Applying saves the profile, turns it on and runs one quick check. You can change the
          target or limits later in EQ.
        </p>
      </Panel>
      <Details summary="Details" testId="quick-review-details">
        <dl>
          {rows.map(([label, value]) => (
            <KV key={label} label={label} value={value} />
          ))}
        </dl>
        {room && (
          <Details summary={`${room.bands.length} bands`} testId="design-details">
            <div className="flex flex-wrap gap-1.5" data-testid="design-bands">
              {room.bands.map((band, index) => (
                <span
                  key={`${band.hz}-${index}`}
                  className="rounded-full bg-[var(--nf-color-surface-sunken)] px-2 py-0.5 font-mono text-[11px] text-[var(--nf-color-text-secondary)]"
                >
                  {band.channel === 'left' ? 'L ' : band.channel === 'right' ? 'R ' : ''}
                  {band.hz.toFixed(0)} Hz · {band.gainDb.toFixed(1)} dB · Q {band.q.toFixed(1)}
                </span>
              ))}
            </div>
          </Details>
        )}
      </Details>
      {!design && (
        <Button size="sm" variant="secondary" onClick={() => void engine.designCorrection()}>
          Design correction
        </Button>
      )}
    </div>
  )
}
