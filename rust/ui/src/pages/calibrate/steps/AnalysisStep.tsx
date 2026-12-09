import { Panel, KV, Hint, ProgressBar, SeriesLegend, type StepProps } from './shared'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { ResponseCurve } from '@/components/ResponseCurve'
import { activePoints, capturedPoints } from '@/lib/survey'

/* ------------------------------------------------------------------ */
/* Step 7 — Analysis                                                  */
/* ------------------------------------------------------------------ */

export function AnalysisStep({ state, engine }: StepProps) {
  const analysis = state.analysis
  const room = analysis?.room
  const active = activePoints(state).length
  if (!analysis) {
    return (
      <Panel title="Analysing points" right={`${capturedPoints(state).length} captured`}>
        <p className="text-[11px] text-[var(--nf-color-text-secondary)]">
          Windowing, drift checks and the field model take a few seconds.
        </p>
        <div className="mt-3">
          <ProgressBar value={state.progress} label="Analysis progress" />
        </div>
        <p className="mt-2 font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
          Excluded points are left out of the average.
        </p>
      </Panel>
    )
  }
  return (
    <div className="grid items-start gap-4 lg:grid-cols-[minmax(0,1.7fr)_minmax(0,0.9fr)]">
      <Panel title="Response" right="1/3 oct smoothing · 20 Hz – 20 kHz">
        <ResponseCurve
          measured={analysis.measuredLeft}
          measuredChannel={state.draft.setup.channelMode === 'both' ? undefined : 'left'}
          target={analysis.target}
          response={state.draft.setup.channelMode === 'both' ? [] : analysis.measuredRight}
          responseChannel="right"
          height={252}
          showLegend={false}
          ariaLabel={
            state.draft.setup.channelMode === 'both'
              ? 'Summed response against the target'
              : 'Measured left and right response against the target'
          }
        />
        <SeriesLegend
          items={[
            {
              label: state.draft.setup.channelMode === 'both' ? 'summed' : 'measured L',
              colour:
                state.draft.setup.channelMode === 'both'
                  ? 'var(--nf-color-chart-series-measured)'
                  : 'var(--nf-color-chart-series-left)',
            },
            { label: 'target', colour: 'var(--nf-color-chart-series-target)', dashed: true },
            ...(state.draft.setup.channelMode === 'both'
              ? []
              : [{ label: 'measured R', colour: 'var(--nf-color-chart-series-right)' }]),
          ]}
        />
        <div className="mt-2 flex flex-wrap items-center justify-between gap-2 border-t border-[var(--nf-color-border-subtle)] pt-2">
          <span className="font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
            Uncertainty {analysis.uncertaintyHighDb.toFixed(1)} dB above 200 Hz · coverage{' '}
            {Math.round(analysis.coverage * 100)}%
          </span>
          <Button variant="ghost" size="sm" onClick={() => engine.addPoints()}>
            Add points
          </Button>
        </div>
      </Panel>

      <div className="flex flex-col gap-4">
        <Panel title="Impulse response" right={room ? room.source : 'not measured'}>
          {room && (
            <div className="flex h-16 items-end gap-0.5" aria-hidden="true">
              {Array.from({ length: 40 }, (_, index) => {
                const tail = Math.exp(-index / 9)
                const amplitude = (index === 0 ? 1 : 0.55 * tail) * (index % 3 === 0 ? 1 : 0.55)
                return (
                  <span
                    key={index}
                    className="w-full rounded-full"
                    style={{
                      height: `${Math.max(2, amplitude * 100)}%`,
                      background:
                        index === 0
                          ? 'var(--nf-color-chart-series-corrected)'
                          : 'var(--nf-color-chart-series-measured)',
                    }}
                  />
                )
              })}
            </div>
          )}
          <dl className="mt-2">
            <KV
              label="Direct"
              value={
                room?.directDelayMs !== null && room?.directDelayMs !== undefined
                  ? `${room.directDelayMs.toFixed(2)} ms`
                  : '—'
              }
            />
            <KV
              label="Signal vs noise"
              value={room?.snrDb != null ? `${room.snrDb.toFixed(0)} dB` : '—'}
            />
            <KV label="RT60" value={`${(room?.rt60?.rt60S ?? analysis.rt60S).toFixed(2)} s`} />
          </dl>
          <div className="mt-2 flex flex-wrap gap-1.5">
            {(room?.modes ?? analysis.modes).map((mode) => (
              <span
                key={mode.hz}
                className="nf-badge !h-5 !px-2 !text-[10.5px]"
                data-tone="warning"
              >
                {mode.hz} Hz · {mode.gainDb.toFixed(1)} dB
              </span>
            ))}
          </div>
          {room && room.rt60Bands.length > 0 && (
            <div
              className="mt-3 border-t border-[var(--nf-color-border-subtle)] pt-2"
              data-testid="room-analysis"
            >
              <p className="nf-eyebrow">RT60 bands</p>
              <div className="mt-1 flex flex-wrap gap-1.5">
                {room.rt60Bands.map((band) => (
                  <span
                    key={band.centerHz}
                    className="rounded-full bg-[var(--nf-color-surface-sunken)] px-2 py-0.5 font-mono text-[11px] text-[var(--nf-color-text-secondary)]"
                  >
                    {band.centerHz} Hz · {band.rt60S === null ? '—' : `${band.rt60S.toFixed(2)} s`}
                  </span>
                ))}
              </div>
              {room.notes.map((note) => (
                <p
                  key={note}
                  className="mt-1.5 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]"
                >
                  {note}
                </p>
              ))}
            </div>
          )}
          {analysis.overfitRisk && (
            <Hint warn>
              Held-out error is higher than training error. Add points before designing.
            </Hint>
          )}
        </Panel>

        <Panel title="Points" right={`${analysis.captured} points · ${analysis.excluded} excluded`}>
          <ul className="space-y-1.5">
            {state.draft.points
              .filter((point) => point.captured)
              .map((point) => (
                <li key={point.id} className="flex items-center gap-2">
                  <Checkbox
                    id={`point-${point.id}`}
                    checked={point.active}
                    onCheckedChange={() => engine.togglePoint(point.id)}
                    aria-label={`Include point ${point.label}`}
                  />
                  <label
                    htmlFor={`point-${point.id}`}
                    className="flex-1 font-mono text-[11px] text-[var(--nf-color-text-secondary)]"
                  >
                    p{point.label} · {point.note ?? 'sample'}
                  </label>
                  <span
                    className="font-mono text-[11px]"
                    style={{
                      color: point.active
                        ? 'var(--nf-color-feedback-live)'
                        : 'var(--nf-color-feedback-warning)',
                    }}
                  >
                    {point.active ? 'active' : 'excluded'}
                  </span>
                </li>
              ))}
          </ul>
          <p className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
            Needs {Math.max(3, active)} active points. Excluding recomputes the average and the
            coverage map; undo lasts 10 s.
          </p>
        </Panel>
      </div>
    </div>
  )
}
