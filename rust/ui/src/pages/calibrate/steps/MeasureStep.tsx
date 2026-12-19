import { Panel, ProgressBar, type StepProps } from './shared'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import {
  AlertTriangle,
  Check,
  CircleCheck,
  Info,
  Loader2,
  Pause,
  Play,
  Smartphone,
  Unlink,
} from 'lucide-react'
import { Button } from '@/components/ui/button'
import { MAP_SPEAKERS, RoomMap, type MapDot } from '@/components/calibrate/RoomMap'
import { useLiveTracking } from '@/hooks/useLiveTracking'
import {
  MOVED_LIMIT_M,
  RING_RADIUS_M,
  autoCaptureDecision,
  captureProblem,
  liveFrame,
  nextTrigger,
  ringCentres,
  sweepMove,
} from '@/lib/autoCapture'
import {
  MAX_SPOTS,
  MIN_SPOTS,
  capturedPoints,
  pointChannelState,
  stopRule,
  suggestedPoint,
  type CaptureProblem,
  type SurveyChannel,
} from '@/lib/survey'

/** Capture errors that mean the audio device went away mid-survey. */
const DEVICE_GONE = new Set(['measure.core_audio', 'measure.backend'])

const CHANNEL_NAMES: Record<SurveyChannel, string> = {
  left: 'Left',
  right: 'Right',
  both: 'Summed',
}

const FIRST_REJECT: Record<CaptureProblem, string> = {
  moved: 'This spot was not saved. Hold still. Retrying now.',
  clipped: 'The mic clipped. This spot was not saved. Retrying now.',
  noisy: 'It was too noisy in the bass. This spot was not saved. Retrying now.',
}
const SECOND_REJECT: Record<CaptureProblem, string> = {
  moved: 'You moved again. Try once more, or skip this spot.',
  clipped: 'The mic clipped again. Try once more, or skip this spot.',
  noisy: 'It was too noisy again. Try once more, or skip this spot.',
}

type Tone = 'neutral' | 'live' | 'warning' | 'spin'

function StatusRow({ tone, title, sub }: { tone: Tone; title: string; sub: string }) {
  return (
    <div role="status" data-testid="measure-status" data-tone={tone}>
      <p className="flex items-center gap-2 text-[15px] font-semibold leading-5">
        {tone === 'spin' ? (
          <Loader2
            className="h-4 w-4 shrink-0 animate-spin text-[var(--accent)]"
            aria-hidden="true"
          />
        ) : tone === 'warning' ? (
          <AlertTriangle
            className="h-4 w-4 shrink-0 text-[var(--nf-color-feedback-warning)]"
            aria-hidden="true"
          />
        ) : (
          <span
            className="h-2 w-2 shrink-0 rounded-full"
            style={{
              background:
                tone === 'live' ? 'var(--nf-color-feedback-live)' : 'var(--nf-color-text-tertiary)',
            }}
            aria-hidden="true"
          />
        )}
        {title}
      </p>
      <p className="mt-1 pl-6 text-[12.5px] leading-[18px] text-[var(--nf-color-text-secondary)]">
        {sub}
      </p>
    </div>
  )
}

function StateCard({
  icon,
  tone,
  title,
  body,
  children,
  testId,
}: {
  icon: ReactNode
  tone: 'warning' | 'danger'
  title: string
  body: string
  children?: ReactNode
  testId: string
}) {
  return (
    <div className="nf-notice px-4 py-3" data-tone={tone} data-testid={testId} role="alert">
      <p className="flex items-center gap-2 text-[13px] font-semibold leading-5">
        {icon}
        {title}
      </p>
      <p className="mt-1 text-[12px] leading-[17px]">{body}</p>
      {Boolean(children) && (
        <div className="mt-3 flex flex-wrap items-center gap-2">{children}</div>
      )}
    </div>
  )
}

/* ------------------------------------------------------------------ */
/* Measure — rings, the live dot and the settle measure (board 2)      */
/* ------------------------------------------------------------------ */

export function MeasureStep({
  state,
  engine,
  onPairPhone,
}: StepProps & { onCancel: () => void; onPairPhone?: () => void }) {
  const tracking = useLiveTracking()
  const stop = stopRule(state)
  const captured = capturedPoints(state).length
  const sweeping = state.busy === 'capture'
  const nextPoint = suggestedPoint(state)
  const seat = state.draft.points[0] ?? null
  const [onMac, setOnMac] = useState(false)

  // A phone mic records only while it is in the survey: nothing captures until it
  // joins, and one that left is reported until it rejoins.
  const noPhone = state.draft.setup.micSource === 'phone' && state.phone !== 'paired'
  const phoneDropped = noPhone && state.phone === 'failed'
  const phoneGone =
    phoneDropped || (!onMac && tracking?.ended != null && tracking.ended !== 'stopped')
  const grille = !onMac && tracking?.running ? tracking.grille : null
  const live = grille !== null
  // Once the seat is measured, its dot pins the map to the real seat.
  const anchor = state.seatAnchor ?? null
  const frame = grille
    ? liveFrame(
        grille.spacingM,
        MAP_SPEAKERS,
        anchor && seat
          ? { live: { x: anchor.xM, y: anchor.yM }, map: { x: seat.x, y: seat.y } }
          : null,
      )
    : null
  const rawDot = tracking?.position?.dot ?? null
  const dot: MapDot | null =
    frame && rawDot
      ? {
          ...frame.toMap({ x: rawDot.xM, y: rawDot.yM }),
          uncertaintyM: rawDot.uncertaintyM * frame.scale,
          tracking: rawDot.tracking,
          still: tracking?.position?.still === true,
        }
      : null
  const finished = stop.settled || stop.atCap
  const ring = finished ? null : nextPoint
  const retry = state.retry && state.retry.pointId === nextPoint?.id ? state.retry : null
  const retrying = retry?.attempts === 1 && sweeping
  const asking = retry !== null && retry.attempts >= 2 && !sweeping
  const failed = state.lastCapture?.accepted === false ? state.lastCapture : null
  const deviceGone = !sweeping && state.error !== null && DEVICE_GONE.has(failed?.code ?? '')
  // A vanished mic or output holds capture until the person confirms its replacement.
  const pendingReason = state.pendingInput
    ? 'Confirm the new microphone first.'
    : state.pendingOutput
      ? 'Confirm the new output first.'
      : null
  const blocked =
    state.busy !== null ||
    asking ||
    deviceGone ||
    phoneGone ||
    noPhone ||
    finished ||
    pendingReason !== null
  // The seat is wherever the listener sits; every other ring sits around the seat anchor.
  const seatRing = ring !== null && ring.id === seat?.id
  const centre = ringCentres(state.draft.points, anchor)?.find((item) => item.id === ring?.id)
  const guided = live && (seatRing || centre !== undefined)
  const decision = autoCaptureDecision({
    tracking:
      guided && rawDot
        ? {
            running: true,
            dot: { x: rawDot.xM, y: rawDot.yM, tracking: rawDot.tracking },
            still: tracking?.position?.still === true,
          }
        : null,
    nextRing: seatRing
      ? { x: 0, y: 0, radiusM: Infinity }
      : centre
        ? { x: centre.xM, y: centre.yM, radiusM: RING_RADIUS_M }
        : null,
    busy: blocked,
  })
  const holding = decision === 'holdStill' && !seatRing

  // The tracking value the engine listener below reads when a sweep starts or ends.
  const trackingRef = useRef(tracking)
  useEffect(() => {
    trackingRef.current = tracking
  })

  // Start one sweep each time the dot settles in the next ring.
  const firedRef = useRef<string | null>(null)
  const ringId = ring?.id ?? null
  useEffect(() => {
    const step = nextTrigger(firedRef.current, decision, ringId, blocked)
    firedRef.current = step.fired
    if (step.fire) void engine.capturePoint()
  }, [decision, ringId, blocked, engine])

  // Judge each finished sweep: a moved, clipped or noisy one is measured again.
  const moveBeforeRef = useRef<number | null>(null)
  const pendingRef = useRef<string | null>(null)
  useEffect(() => {
    let previous = engine.getState()
    return engine.subscribe((current) => {
      const live = trackingRef.current
      if (previous.busy !== 'capture' && current.busy === 'capture') {
        moveBeforeRef.current = live?.lastMoveM ?? null
        pendingRef.current = null
        const point = suggestedPoint(current)
        const liveDot = live?.position?.dot
        if (point && point.id === current.draft.points[0]?.id && liveDot) {
          const anchor = { xM: liveDot.xM, yM: liveDot.yM }
          queueMicrotask(() => engine.setSeatAnchor(anchor))
        }
      }
      if (previous.busy === 'capture' && current.busy !== 'capture') {
        const summary = current.lastCapture
        const problem = captureProblem(
          summary,
          sweepMove(moveBeforeRef.current, live?.lastMoveM ?? null),
        )
        if (problem && summary?.pointId) {
          const id = summary.pointId
          queueMicrotask(() => void engine.rejectCapture(id, problem))
        } else if (summary?.accepted) {
          pendingRef.current = summary.pointId
        }
      }
      previous = current
    })
  }, [engine])

  // The move across a sweep can arrive after the sweep has finished.
  const lastMoveM = tracking?.lastMoveM ?? null
  useEffect(() => {
    const id = pendingRef.current
    const moved = sweepMove(moveBeforeRef.current, lastMoveM)
    if (id === null || moved === null) return
    pendingRef.current = null
    if (moved > MOVED_LIMIT_M) void engine.rejectCapture(id, 'moved')
  }, [lastMoveM, engine])

  const spot = nextPoint?.label ?? String(captured + 1)
  const refineSub = state.refine
    ? `Your ${state.refine.kept} spots are kept. Add as many as you like.`
    : null
  // The status line says where the mic is; the Spots card says what is measuring.
  const inRing = {
    tone: 'live',
    title: 'You are inside the ring',
    sub: 'Keep the mic at ear height.',
  } as const
  const status: { tone: Tone; title: string; sub: string } = sweeping
    ? guided
      ? inRing
      : { tone: 'neutral', title: `You are at spot ${spot}`, sub: 'Keep the mic at ear height.' }
    : stop.settled
      ? {
          tone: 'live',
          title: `${captured} spots measured`,
          sub: 'You can stop here. Continue to see your results.',
        }
      : stop.atCap
        ? stop.canStop
          ? {
              tone: 'live',
              title: `That is all ${MAX_SPOTS} spots`,
              sub: 'Continue to see your results.',
            }
          : {
              tone: 'warning',
              title: 'No spots are left to measure',
              sub: `${MIN_SPOTS} are needed.`,
            }
        : live && (!dot || dot.tracking !== 'ok')
          ? {
              tone: 'warning',
              title: 'Can’t hear the clicks — move closer to the seat',
              sub: 'The dot comes back when the mic hears both speakers.',
            }
          : holding
            ? inRing
            : guided && seatRing
              ? {
                  tone: 'neutral',
                  title: 'Sit at your main seat. Hold the mic at ear height.',
                  sub: 'The first spot is your seat. It sets the ear height.',
                }
              : guided && refineSub
                ? {
                    tone: 'neutral',
                    title: 'Move to a glowing ring to add a spot.',
                    sub: refineSub,
                  }
                : guided
                  ? {
                      tone: 'neutral',
                      title: 'Move to a glowing ring.',
                      sub:
                        state.draft.area === 'sofa'
                          ? 'Spots spread across the sofa. Hold still inside each ring.'
                          : state.draft.setup.micSource === 'phone'
                            ? 'Hold still inside it to measure. The phone ticks when you are in.'
                            : 'Hold still inside it to measure.',
                    }
                  : {
                      tone: 'neutral',
                      title: `Go to spot ${spot} and hold the mic at ear height.`,
                      sub: refineSub ?? 'Then select Capture.',
                    }

  const change = state.convergence?.changeDb ?? null
  const bars = state.convergenceHistory ?? []
  const warnings = state.lastCapture?.warnings ?? []
  const damaged = state.draft.points.filter((point) => point.restoreError && !point.captured)

  let panel: ReactNode
  if (retrying && retry) {
    panel = (
      <StateCard
        testId="capture-retrying"
        tone="warning"
        icon={<AlertTriangle className="h-4 w-4 shrink-0" aria-hidden="true" />}
        title={
          retry.reason === 'moved'
            ? 'You moved during the sweep'
            : `Spot ${retry.label} did not measure cleanly`
        }
        body={FIRST_REJECT[retry.reason]}
      >
        <span className="flex items-center gap-2 text-[12.5px]">
          <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          Retrying…
        </span>
      </StateCard>
    )
  } else if (asking && retry) {
    panel = (
      <StateCard
        testId="capture-retry-or-skip"
        tone="warning"
        icon={<AlertTriangle className="h-4 w-4 shrink-0" aria-hidden="true" />}
        title={`Spot ${retry.label} did not measure cleanly`}
        body={SECOND_REJECT[retry.reason]}
      >
        <Button size="sm" onClick={() => void engine.retryPoint(retry.pointId)}>
          Retry
        </Button>
        {retry.pointId !== seat?.id && (
          <Button variant="secondary" size="sm" onClick={() => engine.skipPoint(retry.pointId)}>
            Skip spot
          </Button>
        )}
      </StateCard>
    )
  } else if (sweeping) {
    panel = (
      <div>
        <p className="text-[15px] font-semibold">Measuring spot {spot}…</p>
        <div className="mt-2.5 flex flex-wrap gap-2" data-testid="channel-progress">
          {(nextPoint ? pointChannelState(state, nextPoint) : []).map(({ channel, done }) => (
            <span
              key={channel}
              data-testid={`channel-${channel}`}
              className="inline-flex items-center gap-1.5 rounded-full border border-[var(--nf-color-border-subtle)] px-2.5 py-1 text-[12px] font-semibold"
            >
              {CHANNEL_NAMES[channel]}
              {done ? (
                <Check
                  className="h-3.5 w-3.5 text-[var(--nf-color-feedback-live)]"
                  aria-label="done"
                />
              ) : (
                <Loader2 className="h-3 w-3 animate-spin text-[var(--accent)]" aria-hidden="true" />
              )}
            </span>
          ))}
        </div>
        <div className="mt-3">
          <ProgressBar value={state.progress} label="Sweep progress" />
        </div>
        <p className="mt-2 text-[12px] text-[var(--nf-color-text-secondary)]">
          Keep still until both speakers finish.
        </p>
        <Button
          variant="ghost"
          size="xs"
          className="mt-2"
          onClick={() => void engine.cancelCapture()}
          data-testid="stop-sweep"
        >
          <Pause className="h-3 w-3" aria-hidden="true" />
          Stop sweep
        </Button>
      </div>
    )
  } else if (stop.settled) {
    panel = (
      <div>
        <p
          className="nf-notice flex items-center gap-2 px-3 py-2.5 text-[13px] font-semibold"
          data-tone="live"
          data-testid="settled-notice"
        >
          <CircleCheck className="h-4 w-4 shrink-0" aria-hidden="true" />
          Results have settled
        </p>
        <p className="mt-2 text-[12px] leading-[17px] text-[var(--nf-color-text-secondary)]">
          More spots would change the average by less than 0.3 dB.
        </p>
      </div>
    )
  } else if (holding) {
    panel = (
      <div className="flex items-center gap-4" data-testid="hold-still">
        <svg viewBox="0 0 56 56" className="h-14 w-14 shrink-0" aria-hidden="true">
          <circle
            cx="28"
            cy="28"
            r="25"
            fill="none"
            stroke="var(--nf-color-border-subtle)"
            strokeWidth="5"
          />
          <circle
            cx="28"
            cy="28"
            r="25"
            fill="none"
            stroke="var(--nf-color-feedback-live)"
            strokeWidth="5"
            strokeLinecap="round"
            strokeDasharray={`${2 * Math.PI * 25 * 0.6} ${2 * Math.PI * 25}`}
            transform="rotate(-90 28 28)"
          />
        </svg>
        <div>
          <p className="text-[15px] font-semibold">Hold still…</p>
          <p className="mt-0.5 text-[12px] text-[var(--nf-color-text-secondary)]">
            Measuring starts in a moment.
          </p>
        </div>
      </div>
    )
  } else if (!guided) {
    panel = (
      <div>
        <p className="text-[12.5px] leading-[18px] text-[var(--nf-color-text-secondary)]">
          Go to the numbered spot, hold still, then select Capture.
        </p>
        {!live && (
          <p className="nf-notice mt-3 flex items-center gap-2 px-3 py-2.5 text-[12px]">
            <Info className="h-4 w-4 shrink-0" aria-hidden="true" />
            Live locating is not available with this mic.
          </p>
        )}
        <Button
          size="sm"
          className="mt-3"
          onClick={() => void engine.capturePoint()}
          disabled={state.busy !== null || !ring || deviceGone || noPhone || pendingReason !== null}
          data-testid="capture-now"
        >
          <Play className="h-3.5 w-3.5" aria-hidden="true" />
          Capture
        </Button>
        {pendingReason && (
          <p className="nf-meta mt-2" data-testid="capture-blocked-reason">
            {pendingReason}
          </p>
        )}
      </div>
    )
  } else {
    panel = (
      <div>
        <p className="text-[13px] font-semibold">Hold still inside a glowing ring.</p>
        <p className="mt-1 text-[12px] leading-[17px] text-[var(--nf-color-text-secondary)]">
          Measuring starts after about 1 second of stillness.
        </p>
      </div>
    )
  }

  return (
    <div className="space-y-4">
      {deviceGone && (
        <StateCard
          testId="device-disconnected"
          tone="danger"
          icon={<Unlink className="h-4 w-4 shrink-0" aria-hidden="true" />}
          title={`${state.pendingInput?.from ?? state.pendingOutput?.from ?? (state.draft.setup.output || 'The output')} disconnected`}
          body="Measuring is paused. Reconnect it to go on. Measured spots are saved."
        >
          <Button
            size="sm"
            onClick={() => {
              engine.dismissError()
              void engine.capturePoint()
            }}
          >
            Retry
          </Button>
        </StateCard>
      )}
      {phoneGone && (
        <StateCard
          testId="phone-disconnected"
          tone={phoneDropped ? 'danger' : 'warning'}
          icon={<Smartphone className="h-4 w-4 shrink-0" aria-hidden="true" />}
          title={phoneDropped ? 'Phone disconnected' : 'Live locating stopped'}
          body={
            phoneDropped
              ? 'The phone is your mic, so measuring is paused. Open Neutrafi Remote on the phone to reconnect. Measured spots are saved.'
              : state.draft.setup.micSource === 'phone'
                ? 'The phone is still your mic. Keep going here on your computer with numbered spots, or reconnect. Measured spots are saved.'
                : 'Keep going with numbered spots, or restart locating. Measured spots are saved.'
          }
        >
          {phoneDropped ? (
            onPairPhone && (
              <Button size="sm" onClick={onPairPhone}>
                Reconnect
              </Button>
            )
          ) : (
            <>
              <Button size="sm" onClick={() => setOnMac(true)}>
                Continue on computer
              </Button>
              <Button variant="secondary" size="sm" onClick={() => tracking?.restart()}>
                Reconnect
              </Button>
            </>
          )}
        </StateCard>
      )}

      <div className="grid gap-4 lg:grid-cols-[minmax(0,1.9fr)_minmax(0,1fr)]">
        <Panel
          title="Your room"
          right={guided ? (state.draft.area === 'sofa' ? 'Whole sofa' : 'Live') : 'Numbered spots'}
        >
          <RoomMap
            points={state.draft.points}
            suggested={ring}
            area={state.draft.area}
            dot={dot}
            numbered={!guided}
            upcoming={guided ? 0 : 5}
            ariaLabel="Top-down room map with the spots to measure"
          />
          <div className="mt-3">
            <StatusRow {...status} />
          </div>
        </Panel>

        <Panel title="Spots" right={`Up to ${MAX_SPOTS}`}>
          <p className="flex items-baseline gap-2">
            <span
              className="text-[40px] font-light leading-none tracking-tight tabular-nums"
              data-testid="spots-measured"
            >
              {captured}
            </span>
            <span className="text-[13px] text-[var(--nf-color-text-secondary)]">measured</span>
          </p>
          <p
            className="mt-3 text-[12.5px] font-semibold"
            style={{ color: stop.settled ? 'var(--nf-color-feedback-live)' : undefined }}
            data-testid="settle-line"
          >
            {change === null
              ? 'Results settle after a few spots'
              : `${stop.settled ? 'Settled' : 'Results settling'}: ${change.toFixed(1)} dB change`}
          </p>
          {bars.length > 0 && (
            <div className="mt-3">
              <div className="flex h-[60px] items-end gap-1.5" aria-hidden="true">
                {bars.map((bar, index) => (
                  <span
                    key={bar.spots}
                    className="w-3 rounded-[3px]"
                    style={{
                      height: Math.min(60, Math.max(3, Math.round(bar.changeDb * 20))),
                      background:
                        index === bars.length - 1
                          ? 'var(--accent)'
                          : 'var(--nf-color-text-primary)',
                      opacity: index === bars.length - 1 ? 1 : 0.3,
                    }}
                  />
                ))}
              </div>
              <p className="mt-1.5 text-[11px] text-[var(--nf-color-text-tertiary)]">
                Change in the average after each spot
              </p>
            </div>
          )}
          <hr className="my-4 border-[var(--nf-color-border-subtle)]" />
          {panel}
          {damaged.length > 0 && (
            <ul
              className="nf-notice mt-3 space-y-1 px-3 py-2 text-[11px] leading-4"
              data-tone="warning"
              data-testid="restore-errors"
            >
              {damaged.map((point) => (
                <li key={point.id}>
                  Spot {point.label} needs measuring again: {point.restoreError}
                </li>
              ))}
            </ul>
          )}
          {warnings.length > 0 && (
            // The live region wraps the list so the items keep their list semantics.
            <div role="status">
              <ul
                className="nf-notice mt-3 space-y-1 px-3 py-2"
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
          <div className="mt-4 flex flex-wrap items-center gap-2">
            {ring && ring.id !== seat?.id && !asking && (
              <Button
                variant="secondary"
                size="sm"
                onClick={() => engine.skipPoint(ring.id)}
                disabled={state.busy !== null}
                data-testid="skip-spot"
              >
                Skip spot
              </Button>
            )}
            {stop.canStop && !finished && (
              <Button
                variant="ghost"
                size="sm"
                onClick={() => engine.finishEarly()}
                disabled={state.busy !== null}
                data-testid="stop-here"
              >
                Stop here
              </Button>
            )}
          </div>
          {!stop.canStop && (
            <p
              className="mt-2 text-[11.5px] text-[var(--nf-color-text-tertiary)]"
              data-testid="stop-note"
            >
              Stop here appears after {MIN_SPOTS} spots.
            </p>
          )}
        </Panel>
      </div>
    </div>
  )
}
