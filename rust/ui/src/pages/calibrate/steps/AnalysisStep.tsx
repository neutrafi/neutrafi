import { useState } from 'react'
import { Panel, KV, Hint, SeriesLegend, type StepProps } from './shared'
import { Loader2 } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { ResponseCurve } from '@/components/ResponseCurve'
import { activePoints, capturedPoints, curveSummary, spotSpread } from '@/lib/survey'

const SPOT_COLOUR = 'color-mix(in srgb, var(--nf-color-text-primary) 40%, transparent)'
const SPREAD_COLOUR = 'color-mix(in srgb, var(--nf-color-text-primary) 15%, transparent)'

/* ------------------------------------------------------------------ */
/* Step 7 — Analysis                                                  */
/* ------------------------------------------------------------------ */

/** Frequencies use the same Hz/kHz rounding as Home. */
function formatFrequency(hz: number): string {
  return hz < 1000 ? `${Math.round(hz)} Hz` : `${(hz / 1000).toFixed(hz < 10000 ? 1 : 0)} kHz`
}

/** "Right 0.12 ms later" from a signed arrival difference, left minus right. */
function arrivalText(delayMatchMs: number | null | undefined): string {
  if (delayMatchMs == null || !Number.isFinite(delayMatchMs)) return '—'
  if (Math.abs(delayMatchMs) < 0.005) return 'Matched'
  return `${delayMatchMs > 0 ? 'Left' : 'Right'} ${Math.abs(delayMatchMs).toFixed(2)} ms later`
}

/** "Right +0.8 dB" from a signed L−R level difference. */
function levelText(levelMatchDb: number | null | undefined): string {
  if (levelMatchDb == null || !Number.isFinite(levelMatchDb)) return '—'
  if (Math.abs(levelMatchDb) < 0.05) return 'Matched'
  return `${levelMatchDb > 0 ? 'Left' : 'Right'} +${Math.abs(levelMatchDb).toFixed(1)} dB`
}

export function AnalysisStep({ state, engine }: StepProps) {
  const analysis = state.analysis
  const room = analysis?.room
  const captured = capturedPoints(state)
  const active = activePoints(state).length
  /** The spot the person unticked last, for the "left out" notice and Undo. */
  const [lastExcluded, setLastExcluded] = useState<string | null>(null)
  const excludedPoint = lastExcluded
    ? state.draft.points.find((point) => point.id === lastExcluded && !point.active)
    : null
  const toggleSpot = (id: string) => {
    const point = state.draft.points.find((candidate) => candidate.id === id)
    setLastExcluded(point?.active ? id : null)
    engine.togglePoint(id)
  }
  const activeIds = new Set(activePoints(state).map((point) => point.id))
  const spotCurves = (analysis?.spots ?? [])
    .filter((spot) => activeIds.has(spot.pointId))
    .map((spot) => spot.magnitude)
  const spread = spotSpread(spotCurves)
  const micName =
    state.draft.importedMic?.model ||
    state.inputs.find((device) => device.uid === state.draft.setup.inputUid)?.name ||
    state.draft.setup.input ||
    '—'
  const micValue =
    micName === '—'
      ? '—'
      : `${micName} · ${state.draft.importedMic ? 'calibrated' : 'uncalibrated'}`
  if (!analysis && state.busy === null && state.error) {
    return (
      <Panel title="The spots are not analysed" right={`${captured.length} captured`}>
        <p className="text-[11px] text-[var(--nf-color-text-secondary)]">
          Your recordings are kept. Go back to measure a spot again, or try once more.
        </p>
        <Button
          size="sm"
          className="mt-3"
          onClick={() => {
            engine.dismissError()
            void engine.analyze()
          }}
        >
          Try again
        </Button>
      </Panel>
    )
  }
  if (!analysis) {
    return (
      <Panel title="Analysing points" right={`${captured.length} captured`}>
        <p className="text-[11px] text-[var(--nf-color-text-secondary)]">
          Windowing, drift checks and the field model take a few seconds.
        </p>
        <p
          role="status"
          className="mt-3 flex items-center gap-2 text-[11px] text-[var(--nf-color-text-secondary)]"
        >
          <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          Analysing the spots…
        </p>
        <p className="mt-2 font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
          Excluded points are left out of the average.
        </p>
      </Panel>
    )
  }
  return (
    <div className="space-y-4">
      <div className="grid items-start gap-4 lg:grid-cols-[minmax(0,1.7fr)_minmax(0,0.9fr)]">
        <Panel title="Response at your spots" right="1/6 octave smoothing">
          <ResponseCurve
            measured={analysis.measuredLeft}
            measuredChannel={state.draft.setup.channelMode === 'both' ? undefined : 'left'}
            response={state.draft.setup.channelMode === 'both' ? [] : analysis.measuredRight}
            responseChannel="right"
            spots={spotCurves}
            band={spread}
            height={252}
            summary={`Average of ${capturedPoints(state).length} spots. ${curveSummary(analysis.measuredLeft)}`}
            showLegend={false}
            ariaLabel={
              state.draft.setup.channelMode === 'both'
                ? 'Summed response at your spots'
                : 'Left and right average response at your spots'
            }
          />
          <SeriesLegend
            items={[
              ...(state.draft.setup.channelMode === 'both'
                ? [{ label: 'summed', colour: 'var(--nf-color-chart-series-measured)' }]
                : [
                    { label: 'Left average', colour: 'var(--nf-color-chart-series-left)' },
                    { label: 'Right average', colour: 'var(--nf-color-chart-series-right)' },
                  ]),
              ...(spotCurves.length > 0 ? [{ label: 'Each spot', colour: SPOT_COLOUR }] : []),
              ...(spread
                ? [{ label: 'Spread across spots', colour: SPREAD_COLOUR, band: true }]
                : []),
            ]}
          />
          <div className="mt-3 border-t border-[var(--nf-color-border-subtle)] pt-2">
            <p className="nf-eyebrow">Room modes</p>
            <div className="mt-1.5 flex flex-wrap gap-1.5">
              {analysis.modes.length > 0 ? (
                analysis.modes.map((mode) => (
                  <span
                    key={mode.hz}
                    className="nf-badge !h-5 !px-2 !text-[10.5px]"
                    data-tone="warning"
                  >
                    {formatFrequency(mode.hz)} · {mode.gainDb >= 0 ? '+' : '−'}
                    {Math.abs(mode.gainDb).toFixed(1)} dB
                  </span>
                ))
              ) : (
                <span className="font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
                  —
                </span>
              )}
            </div>
            <p className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
              Peaks are corrected first. Narrow dips are left alone.
            </p>
          </div>
        </Panel>

        <div className="flex flex-col gap-4">
          <Panel title="Room">
            <dl>
              <KV
                label="RT60 (500 Hz–2 kHz)"
                value={(() => {
                  const rt60 = room?.rt60?.rt60S ?? analysis.rt60S
                  return rt60 === null ? '—' : `${rt60.toFixed(2)} s`
                })()}
              />
              <KV label="Arrival difference" value={arrivalText(analysis.delayMatchMs)} />
              <KV label="Level difference" value={levelText(analysis.levelMatchDb)} />
              <KV label="Mic" value={micValue} />
            </dl>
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
                      {formatFrequency(band.centerHz)} ·{' '}
                      {band.rt60S === null ? '—' : `${band.rt60S.toFixed(2)} s`}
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
          </Panel>

          <Panel title="Spots" right={`${active} of ${captured.length} included`}>
            {excludedPoint && (
              <div className="nf-notice mb-2.5 flex items-center gap-2 px-3 py-2" role="status">
                <p className="flex-1 text-[11px] leading-4">
                  Spot {excludedPoint.label} left out. Average updated.
                </p>
                <Button
                  variant="ghost"
                  size="xs"
                  data-testid="spot-excluded-undo"
                  onClick={() => toggleSpot(excludedPoint.id)}
                >
                  Undo
                </Button>
              </div>
            )}
            <ul className="space-y-1.5">
              {captured.map((point, index) => (
                <li
                  key={point.id}
                  className="flex items-center gap-2"
                  data-testid={`spot-row-${point.id}`}
                >
                  <Checkbox
                    id={`point-${point.id}`}
                    checked={point.active}
                    onCheckedChange={() => toggleSpot(point.id)}
                    aria-label={`Include spot ${point.label}`}
                  />
                  <label
                    htmlFor={`point-${point.id}`}
                    className="flex-1 font-mono text-[11px] text-[var(--nf-color-text-secondary)]"
                    style={{
                      color: point.active ? undefined : 'var(--nf-color-text-tertiary)',
                    }}
                  >
                    Spot {point.label}
                    {index === 0 ? ' · seat' : ''}
                  </label>
                </li>
              ))}
            </ul>
            <div className="mt-2 flex flex-wrap items-center justify-between gap-2">
              <p className="text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
                Unticked spots are left out of the average.
              </p>
              <Button variant="ghost" size="sm" onClick={() => engine.addPoints()}>
                Add points
              </Button>
            </div>
            {analysis.overfitRisk && (
              <Hint warn>
                Held-out error is higher than training error. Add points before designing.
              </Hint>
            )}
          </Panel>
        </div>
      </div>
    </div>
  )
}
