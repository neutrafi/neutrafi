import { Panel, KV, ProgressBar, type StepProps } from './shared'
import { useState } from 'react'
import { AlertTriangle, Check, Pause, Play, RotateCcw } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { LevelMeter } from '@/components/calibrate/LevelMeter'
import { RoomMap } from '@/components/calibrate/RoomMap'
import {
  MAX_SPOTS,
  MIN_SPOTS,
  capturedPoints,
  channelLabel,
  pointChannelState,
  pointChannelsComplete,
  requiredChannels,
  spotProgress,
  stopRule,
  suggestedPoint,
} from '@/lib/survey'

/* ------------------------------------------------------------------ */
/* Step 6 — Measuring                                                 */
/* ------------------------------------------------------------------ */

export function MeasureStep({ state, engine, onCancel }: StepProps & { onCancel: () => void }) {
  const progress = spotProgress(state)
  const stop = stopRule(state)
  const captured = capturedPoints(state).length
  const busy = state.busy === 'capture'
  const nextPoint = suggestedPoint(state)
  const [paused, setPaused] = useState(false)
  const summary = state.lastCapture
  const warnings = summary?.warnings ?? []
  const live = state.levelLive !== null
  const reading = live ? { ...state.level, levelDb: state.levelLive as number } : state.level
  const drift =
    summary?.driftPpm === null || summary?.driftPpm === undefined
      ? null
      : `${summary.driftPpm.toFixed(1)} ppm`
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1.7fr)_minmax(0,0.9fr)]">
      <Panel
        title={busy ? 'Capturing' : 'Ready to capture'}
        right={nextPoint ? `Spot ${captured + 1} of ${progress.planned}` : 'All spots captured'}
      >
        <div className="flex items-baseline justify-between gap-2">
          <p className="font-mono text-[30px] font-medium tabular-nums">
            {Math.round(state.progress)}%
          </p>
          <p className="font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
            {busy
              ? 'Sweep in progress · 5 s'
              : nextPoint
                ? `${nextPoint.note ?? `Point ${nextPoint.label}`} · one 5 s sweep`
                : 'Capture complete'}
          </p>
        </div>
        <div className="mt-2">
          <ProgressBar value={state.progress} label="Sweep progress" />
        </div>
        <div className="mt-3 flex flex-wrap items-center gap-3">
          <div
            className="flex items-center gap-2"
            data-testid="channel-progress"
            role="status"
            aria-label="Per-channel progress for this position"
          >
            {requiredChannels(state).map((channel) => {
              const done = nextPoint
                ? pointChannelState(state, nextPoint).find(
                    (candidate) => candidate.channel === channel,
                  )?.done
                : true
              return (
                <span
                  key={channel}
                  data-testid={`channel-${channel}`}
                  className="inline-flex items-center gap-1 rounded-full border border-[var(--nf-color-border-subtle)] px-2 py-0.5 font-mono text-[11px]"
                >
                  {channelLabel(channel)}
                  <span
                    style={{
                      color: done
                        ? 'var(--nf-color-feedback-live)'
                        : 'var(--nf-color-text-tertiary)',
                    }}
                  >
                    {done ? '✓' : '—'}
                  </span>
                </span>
              )
            })}
          </div>
          <span className="font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
            20 Hz – 20 kHz · fade 10 ms ·{' '}
            {state.draft.setup.timing === 'loopback' ? 'loopback reference' : 'no reference'}
          </span>
        </div>
        <div className="mt-3">
          <LevelMeter reading={reading} busy={busy} />
        </div>
        <div className="mt-3 grid grid-cols-2 gap-2 sm:grid-cols-4">
          {[
            ['Mic level', `${reading.levelDb.toFixed(1)} dBFS`],
            ['Drift', drift ?? (busy ? 'measuring' : '—')],
            ['Warnings', `${warnings.length}`],
            ['Signal vs noise', summary?.snrDb != null ? `${summary.snrDb.toFixed(0)} dB` : '—'],
          ].map(([label, value]) => (
            <div key={label} className="nf-tile !rounded-[14px] px-3 py-2">
              <p className="text-[11px] text-[var(--nf-color-text-tertiary)]">{label}</p>
              <p className="mt-0.5 text-[13px] font-semibold tabular-nums">{value}</p>
            </div>
          ))}
        </div>
        <div
          className="nf-notice mt-3 flex flex-wrap items-center gap-2 px-3 py-2 text-[11px] leading-4"
          data-tone={stop.settled || stop.atCap ? 'live' : undefined}
          data-testid="stop-status"
          role="status"
        >
          <span className="flex-1">
            {stop.settled
              ? 'Results have settled. Continue to see them.'
              : stop.atCap
                ? stop.canStop
                  ? `That is all ${MAX_SPOTS} spots. Continue to see the results.`
                  : `No spots are left to measure. ${MIN_SPOTS} are needed.`
                : stop.canStop
                  ? 'More spots make the bass more reliable. You can stop here.'
                  : `Measure at least ${MIN_SPOTS} spots. ${stop.captured} done.`}
          </span>
          {stop.canStop && !stop.settled && !stop.atCap && (
            <Button
              variant="secondary"
              size="xs"
              onClick={() => engine.finishEarly()}
              disabled={busy}
              data-testid="stop-here"
            >
              Stop here
            </Button>
          )}
        </div>
        {summary?.accepted && (
          <p
            className="mt-3 flex items-start gap-1.5 nf-notice px-3 py-2 text-[11px] leading-4"
            data-tone="live"
          >
            <Check className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
            {summary.message}
          </p>
        )}
        {warnings.length > 0 && (
          // The live region wraps the list so the items keep their list semantics.
          <div role="status">
            <ul
              className="nf-notice mt-2 space-y-1 px-3 py-2"
              data-tone="warning"
              data-testid="capture-warnings"
            >
              {warnings.map((warning) => (
                <li key={warning.code} className="flex items-start gap-1.5 text-[11px] leading-4">
                  <AlertTriangle
                    className="mt-0.5 h-3 w-3 shrink-0 text-[var(--nf-color-feedback-warning)]"
                    aria-hidden="true"
                  />
                  {warning.message}
                </li>
              ))}
            </ul>
          </div>
        )}
        <div className="mt-3 flex flex-wrap gap-2">
          <Button
            size="sm"
            onClick={() => {
              setPaused(false)
              void engine.capturePoint()
            }}
            disabled={busy || !nextPoint}
            data-testid="capture-now"
          >
            <Play className="h-3.5 w-3.5" aria-hidden="true" />
            {busy ? 'Capturing…' : 'Capture now'}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => {
              setPaused(true)
              void engine.cancelCapture()
            }}
            disabled={!busy}
            data-testid="stop-sweep"
          >
            <Pause className="h-3.5 w-3.5" aria-hidden="true" />
            Stop sweep
          </Button>
          <Button variant="ghost" size="sm" onClick={onCancel}>
            Cancel measurement
          </Button>
          <span className="self-center font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
            {paused
              ? 'Stopping · device released · playback restored'
              : 'Keep still. The sweep is 5 seconds.'}
          </span>
        </div>
      </Panel>

      <div className="flex flex-col gap-4">
        <Panel
          title="This point"
          right={nextPoint ? `${captured + 1} of ${progress.planned}` : 'done'}
        >
          <RoomMap points={state.draft.points} suggested={nextPoint} compact />
          <dl className="mt-2">
            <KV label="Position" value="±3 cm" />
            <KV label="Level" value={`${reading.levelDb.toFixed(1)} dBFS`} />
            <KV label="Drift" value={drift ?? '—'} />
            <KV
              label="Direct"
              value={
                summary?.directDelayMs != null ? `${summary.directDelayMs.toFixed(2)} ms` : '—'
              }
            />
            <KV label="Saved" value="after a clean sweep" />
          </dl>
          <p className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
            A point is stored only when the sweep passes. A cancelled or clipped sweep stores
            nothing, and retry is always available per position.
          </p>
        </Panel>

        <Panel title="Positions" right={`${captured} of ${progress.planned} captured`}>
          <ul className="space-y-1.5" data-testid="position-list">
            {state.draft.points.map((point) => {
              const channels = pointChannelState(state, point)
              const complete = pointChannelsComplete(state, point)
              return (
                <li key={point.id} className="flex flex-wrap items-center gap-2">
                  <span className="min-w-0 flex-1 font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
                    p{point.label} · {point.note ?? 'sample'}
                  </span>
                  {channels.map(({ channel, done }) => (
                    <span
                      key={channel}
                      data-testid={`point-${point.id}-${channel}`}
                      className="inline-flex items-center gap-1 rounded-full bg-[var(--nf-color-surface-sunken)] px-1.5 py-0.5 font-mono text-[11px]"
                    >
                      {channelLabel(channel)}
                      <span
                        style={{
                          color: done
                            ? 'var(--nf-color-feedback-live)'
                            : 'var(--nf-color-text-tertiary)',
                        }}
                      >
                        {done ? '✓' : '—'}
                      </span>
                    </span>
                  ))}
                  <span
                    className="font-mono text-[11px]"
                    style={{
                      color: complete
                        ? 'var(--nf-color-feedback-live)'
                        : point.skipped
                          ? 'var(--nf-color-feedback-warning)'
                          : 'var(--nf-color-text-tertiary)',
                    }}
                  >
                    {point.restoreError
                      ? `needs re-measure: ${point.restoreError}`
                      : complete && point.restored
                        ? 'restored'
                        : complete
                          ? 'captured'
                          : point.skipped
                            ? 'skipped'
                            : 'pending'}
                  </span>
                  {channels.map(({ channel }) => (
                    <Button
                      key={`retry-${channel}`}
                      variant="ghost"
                      size="xs"
                      onClick={() => void engine.retryPoint(point.id, channel)}
                      disabled={busy}
                      aria-label={`Retry point ${point.label} ${channelLabel(channel)}`}
                    >
                      <RotateCcw className="h-3 w-3" aria-hidden="true" />
                      {channelLabel(channel)}
                    </Button>
                  ))}
                </li>
              )
            })}
          </ul>
        </Panel>
      </div>
    </div>
  )
}
