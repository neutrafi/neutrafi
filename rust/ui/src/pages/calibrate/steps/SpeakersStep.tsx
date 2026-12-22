import { Details, FieldLabel, KV, Panel, type StepProps } from './shared'
import { useEffect, useRef, useState } from 'react'
import { AlertTriangle, Check, Loader2, RefreshCw, Speaker, Volume2 } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Input } from '@/components/ui/input'
import { useLiveTracking } from '@/hooks/useLiveTracking'
import { ANCHOR_SPEAKERS } from '@/lib/survey'
import {
  confirmedAnchors,
  notStartedReason,
  stoppedReason,
  silentTitle,
  speakerPhase,
  type SpeakerPhase,
} from '@/lib/speakerCheck'

/* ------------------------------------------------------------------ */
/* Step 2 — Find your speakers                                        */
/* ------------------------------------------------------------------ */

/** Front view of the two speakers in a recessed well; decorative only. */
function SpeakerArt({
  active,
  found,
}: {
  active: 'left' | 'right' | null
  found: readonly [boolean, boolean]
}) {
  return (
    <div className="nf-well relative overflow-hidden" style={{ height: 286 }} aria-hidden="true">
      <div className="flex h-full items-center justify-around">
        {(['left', 'right'] as const).map((side, index) => {
          const isActive = active === side
          const angle = side === 'left' ? 37 : 143
          return (
            <div
              key={side}
              className="relative flex h-full w-[150px] flex-col items-center justify-center"
            >
              {isActive && (
                <>
                  <span
                    className="absolute left-1/2 top-[151px] h-[150px] w-[150px] -translate-x-1/2 -translate-y-1/2 rounded-full border-2"
                    style={{ borderColor: 'color-mix(in srgb, var(--accent) 18%, transparent)' }}
                  />
                  <span
                    className="absolute left-1/2 top-[151px] h-[112px] w-[112px] -translate-x-1/2 -translate-y-1/2 rounded-full border-2"
                    style={{ borderColor: 'color-mix(in srgb, var(--accent) 38%, transparent)' }}
                  />
                </>
              )}
              <div
                className="nf-tile relative flex h-[186px] w-[118px] flex-col items-center !rounded-[12px]"
                data-selected={isActive || undefined}
                style={{
                  background:
                    'linear-gradient(180deg, var(--nf-glass-control-top), var(--nf-glass-control-bottom))',
                }}
              >
                <span
                  className="absolute left-1/2 top-[22px] h-[26px] w-[26px] -translate-x-1/2 rounded-full border"
                  style={{
                    background: 'var(--nf-color-surface-sunken)',
                    borderColor: 'var(--nf-color-border-subtle)',
                  }}
                />
                <span
                  className="absolute left-1/2 top-[109px] h-[78px] w-[78px] -translate-x-1/2 -translate-y-1/2 rounded-full border-2"
                  style={{
                    background: 'var(--nf-color-surface-sunken)',
                    borderColor: 'var(--nf-color-border-subtle)',
                  }}
                />
                <span
                  className="absolute left-1/2 top-[109px] h-[26px] w-[26px] -translate-x-1/2 -translate-y-1/2 rounded-full"
                  style={{
                    background: 'var(--nf-color-surface-raised, var(--nf-color-border-subtle))',
                  }}
                />
                {found[index] && (
                  <span
                    className="absolute -right-[13px] -top-[13px] flex h-[26px] w-[26px] items-center justify-center rounded-full"
                    style={{
                      background: 'var(--nf-color-feedback-live)',
                      boxShadow:
                        '0 0 8px color-mix(in srgb, var(--nf-color-feedback-live) 60%, transparent)',
                    }}
                  >
                    <Check className="h-3.5 w-3.5 text-white" />
                  </span>
                )}
                <span
                  className="absolute top-[47px] whitespace-nowrap rounded-full border px-2.5 py-[3px] text-[11.5px] font-medium"
                  style={{
                    borderColor: 'var(--accent)',
                    color: 'var(--accent)',
                    [side === 'left' ? 'left' : 'right']: 'calc(100% + 10px)',
                  }}
                >
                  2–3 cm
                </span>
              </div>
              {isActive && (
                <>
                  <span
                    className="absolute h-[12px] w-[96px] rounded-full"
                    style={{
                      background: 'var(--nf-color-text-primary)',
                      left: side === 'left' ? 81 : -21,
                      top: 109,
                      transformOrigin: 'left center',
                      transform: `rotate(${angle}deg)`,
                    }}
                  />
                  <span
                    className="absolute h-[12px] w-[12px] rounded-full"
                    style={{
                      background: 'var(--nf-color-border-strong, var(--nf-color-text-secondary))',
                      left: side === 'left' ? 75 : 63,
                      top: 109,
                    }}
                  />
                </>
              )}
              <span
                className="absolute text-[12.5px] font-semibold"
                style={{
                  bottom: 10,
                  color:
                    isActive || found[index]
                      ? 'var(--nf-color-text-primary)'
                      : 'var(--nf-color-text-secondary)',
                }}
              >
                {side === 'left' ? 'Left' : 'Right'}
              </span>
            </div>
          )
        })}
      </div>
    </div>
  )
}

const DISTANCE_KEYS = ['left', 'right', 'height'] as const

function distanceValid(value: string): boolean {
  const trimmed = value.trim()
  if (trimmed === '') return false
  const numeric = Number(trimmed)
  return Number.isFinite(numeric) && numeric >= 0.3 && numeric <= 10
}

export function SpeakersStep({ state, engine }: StepProps) {
  const tracking = useLiveTracking()
  const phase: SpeakerPhase = speakerPhase(tracking)
  const grille = tracking?.grille ?? null
  const anchors = state.draft.anchors
  const [manualFound, setManualFound] = useState<[boolean, boolean]>([false, false])
  const [distances, setDistances] = useState({ left: '', right: '', height: '' })
  const distancesValid = DISTANCE_KEYS.every((key) => distanceValid(distances[key]))
  const distanceInvalid = DISTANCE_KEYS.some(
    (key) => distances[key].trim() !== '' && !distanceValid(distances[key]),
  )

  // A live attempt starts afresh every time locating (re)starts. The holds
  // already requested stay remembered for the attempt.
  const wasRunning = useRef(false)
  const holdRequested = useRef<[boolean, boolean]>([false, false])
  // The failed check resets its own holds; this remembers what the attempt
  // heard so the Silent card can name the side that never completed.
  const [heldLog, setHeldLog] = useState<[boolean, boolean]>([false, false])
  const heldSeen: [boolean, boolean] =
    tracking?.running &&
    !tracking.grille &&
    !tracking.grilleFailed &&
    (tracking.held[0] || tracking.held[1])
      ? [tracking.held[0], tracking.held[1]]
      : tracking?.running
        ? heldLog
        : [false, false]
  if (heldSeen[0] !== heldLog[0] || heldSeen[1] !== heldLog[1]) setHeldLog(heldSeen)
  useEffect(() => {
    const live = tracking?.running ? tracking : null
    if (!live) {
      wasRunning.current = false
      holdRequested.current = [false, false]
      return
    }
    if (!wasRunning.current) {
      wasRunning.current = true
      holdRequested.current = [false, false]
    }
    if (live.grille || live.grilleFailed) return
    if (!live.held[0] && !holdRequested.current[0]) {
      holdRequested.current[0] = true
      live.hold(0)
    } else if (live.held[0] && !live.held[1] && !holdRequested.current[1]) {
      holdRequested.current[1] = true
      live.hold(1)
    }
  })

  // The confirmed speakers live in the draft so the footer's Continue rule
  // sees them: only a clean grille confirms both (positions guide only).
  useEffect(() => {
    if (phase === 'manual' || phase === 'starting') return
    const target = confirmedAnchors(phase)
    for (const id of ['left', 'right', 'centre', 'sub']) {
      if (target.includes(id) !== anchors.includes(id)) engine.toggleAnchor(id)
    }
  }, [phase, anchors, engine])

  const held: [boolean, boolean] =
    phase === 'manual'
      ? manualFound
      : [
          Boolean(tracking?.held[0]) || Boolean(grille),
          Boolean(tracking?.held[1]) || Boolean(grille),
        ]
  const foundCount = (held[0] ? 1 : 0) + (held[1] ? 1 : 0)
  const listening =
    phase === 'left' || phase === 'failed' ? 'left' : phase === 'leftFound' ? 'right' : null
  const active = phase === 'bothFound' || phase === 'swapped' ? null : (listening ?? 'left')
  const done = phase === 'bothFound'
  const spacing = grille ? `${grille.spacingM.toFixed(2)} m` : '—'
  const stopped = stoppedReason(tracking)
  const title = done
    ? 'Both speakers found'
    : phase === 'manual'
      ? 'Find your speakers'
      : phase === 'leftFound'
        ? 'Now hold the mic 2–3 cm from the right speaker'
        : 'Hold the mic 2–3 cm from the left speaker'
  const body = done
    ? 'Now sit at your main seat for the next step.'
    : phase === 'manual'
      ? 'Neutrafi finds them with quiet clicks and your microphone.'
      : 'Point it at the larger driver. Quiet clicks play from each speaker in turn.'

  const restart = () => tracking?.restart()
  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1.5fr)_minmax(0,1fr)]">
      <Panel>
        <SpeakerArt active={active} found={held} />
        <h2 className="mt-4 text-[18px] font-semibold leading-6">{title}</h2>
        <p className="mt-1.5 text-[13px] leading-[19px] text-[var(--nf-color-text-secondary)]">
          {body}
        </p>

        {phase === 'swapped' ? (
          <div
            className="nf-notice mt-4 flex items-start gap-2.5 px-3.5 py-2.5"
            data-tone="warning"
          >
            <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden="true" />
            <div className="min-w-0 flex-1">
              <p className="text-[13px] font-semibold leading-5">Left and right are swapped</p>
              <p className="mt-0.5 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
                The left click came from the right speaker.
              </p>
              <div className="mt-2.5 flex flex-wrap gap-2">
                <Button
                  size="sm"
                  onClick={() => {
                    engine.swapOutputChannels()
                    restart()
                  }}
                >
                  Swap channels
                </Button>
                <Button variant="secondary" size="sm" onClick={restart}>
                  Retry
                </Button>
              </div>
            </div>
          </div>
        ) : phase === 'failed' ? (
          <div
            className="nf-notice mt-4 flex items-start gap-2.5 px-3.5 py-2.5"
            data-tone="warning"
          >
            <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden="true" />
            <div className="min-w-0 flex-1">
              <p className="text-[13px] font-semibold leading-5">{silentTitle(heldLog)}</p>
              <p className="mt-0.5 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
                Check that it is on and connected, then try again.
              </p>
              <div className="mt-2.5 flex flex-wrap gap-2">
                <Button size="sm" onClick={restart}>
                  Retry
                </Button>
              </div>
            </div>
          </div>
        ) : phase === 'manual' ? (
          <div
            className="nf-notice mt-4 flex items-start gap-2.5 px-3.5 py-2.5"
            data-tone="warning"
            data-testid="not-locating"
          >
            <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden="true" />
            <div className="min-w-0 flex-1">
              <p className="text-[13px] font-semibold leading-5">
                Locating is not running, so no clicks play
              </p>
              <p className="mt-0.5 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
                {stopped ?? notStartedReason(state)} To go on without it, enter the speaker
                distances and mark each speaker yourself.
              </p>
              <div className="mt-2.5 flex flex-wrap gap-2">
                {stopped && (
                  <Button size="sm" onClick={restart}>
                    Try again
                  </Button>
                )}
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={!distancesValid}
                  title={distancesValid ? undefined : 'Enter the speaker distances first.'}
                  onClick={() => setManualFound(([, right]) => [true, right])}
                >
                  Left found
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={!distancesValid}
                  title={distancesValid ? undefined : 'Enter the speaker distances first.'}
                  onClick={() => setManualFound(([left]) => [left, true])}
                >
                  Right found
                </Button>
              </div>
            </div>
          </div>
        ) : (
          <div className="mt-4 flex flex-wrap items-center gap-2" role="status">
            {done ? (
              <span className="inline-flex items-center gap-1.5 text-[12px] font-medium text-[var(--nf-color-feedback-live)]">
                <Check className="h-3.5 w-3.5" aria-hidden="true" />
                Speakers are {grille?.spacingM.toFixed(2)} m apart
              </span>
            ) : (
              <>
                <span className="inline-flex items-center gap-1.5 text-[12px] text-[var(--nf-color-text-secondary)]">
                  <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                  {phase === 'starting' ? 'Starting the clicks…' : 'Listening for clicks…'}
                </span>
                <Button variant="secondary" size="sm" className="ml-auto" onClick={restart}>
                  <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
                  Retry
                </Button>
              </>
            )}
          </div>
        )}

        {tracking?.error && phase !== 'manual' && (
          <p className="mt-2 flex items-start gap-1.5 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]">
            <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
            {tracking.error}
          </p>
        )}

        {phase === 'manual' && (
          <Details summary="Enter speaker distances" testId="speaker-distances">
            <p className="text-[12px] font-medium">Which speakers can play a locating chirp?</p>
            <div
              className="mt-2 grid gap-2 sm:grid-cols-2"
              role="group"
              aria-label="Reference speakers"
            >
              {ANCHOR_SPEAKERS.map((speaker) => {
                const enabled = anchors.includes(speaker.id)
                const id = `anchor-${speaker.id}`
                return (
                  <label
                    key={speaker.id}
                    htmlFor={id}
                    data-selected={enabled}
                    className="nf-tile flex cursor-pointer items-center gap-2.5 !rounded-[14px] px-3.5 py-2.5 text-[12px]"
                  >
                    <Checkbox
                      id={id}
                      checked={enabled}
                      onCheckedChange={() => engine.toggleAnchor(speaker.id)}
                    />
                    {speaker.label}
                  </label>
                )
              })}
            </div>
            <p className="mt-3 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
              {anchors.length < 2
                ? 'At least two reference points are needed.'
                : anchors.length === 2
                  ? '2 points → left/right only. With two speakers, Neutrafi won’t claim height.'
                  : '3+ points enable 3-D locating. A missing sub is allowed.'}
            </p>
            <div className="mt-3 grid grid-cols-3 gap-2">
              {[
                ['left', 'Distance L'],
                ['right', 'Distance R'],
                ['height', 'Mic height'],
              ].map(([key, label]) => (
                <div key={key}>
                  <FieldLabel htmlFor={`geometry-${key}`}>{label}</FieldLabel>
                  <div className="mt-1 flex items-center gap-1">
                    <Input
                      id={`geometry-${key}`}
                      inputMode="decimal"
                      value={distances[key as keyof typeof distances]}
                      onChange={(event) =>
                        setDistances((current) => ({ ...current, [key]: event.target.value }))
                      }
                      className="h-8 font-mono text-[11px]"
                    />
                    <span className="font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
                      m
                    </span>
                  </div>
                </div>
              ))}
            </div>
            <p className="mt-3 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
              Entering distances switches to manual locating. Distances are validated 0.3–10 m;
              inconsistent geometry warns but does not block.
            </p>
            {!distancesValid && (
              <p
                role="status"
                data-testid="speaker-distance-note"
                className="mt-1 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]"
              >
                {distanceInvalid
                  ? 'Distances must be between 0.3 and 10 m.'
                  : 'Enter the left, right and mic height distances to answer the speaker check.'}
              </p>
            )}
            <p className="mt-2 nf-well px-2.5 py-2 font-mono text-[11px] text-[var(--nf-color-text-secondary)]">
              Tracking · {anchors.length >= 3 ? '3-D' : '2-D'}
            </p>
            {state.error && (
              <p className="mt-2 flex items-start gap-1.5 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]">
                <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
                {state.error}
              </p>
            )}
          </Details>
        )}
      </Panel>

      <Panel title="Speakers" right={`${foundCount} of 2 found`}>
        {(['left', 'right'] as const).map((side, index) => {
          const isFound = held[index]
          const isListening = listening === side
          return (
            <div
              key={side}
              className="flex items-center gap-2.5 border-b border-[var(--nf-color-border-subtle)] py-2.5"
            >
              <span className="nf-well flex h-9 w-9 shrink-0 items-center justify-center rounded-[10px]">
                <Speaker
                  className="h-4 w-4 text-[var(--nf-color-text-secondary)]"
                  aria-hidden="true"
                />
              </span>
              <span className="text-[14px] font-semibold">
                {side === 'left' ? 'Left' : 'Right'}
              </span>
              <span
                className="ml-auto inline-flex items-center gap-1.5 text-[12.5px] font-semibold"
                style={{
                  color: isFound
                    ? 'var(--nf-color-feedback-live)'
                    : isListening
                      ? 'var(--accent)'
                      : 'var(--nf-color-text-tertiary)',
                }}
              >
                {isFound ? (
                  <Check className="h-3.5 w-3.5" aria-hidden="true" />
                ) : isListening ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                ) : null}
                {isFound ? 'Found' : isListening ? 'Listening…' : 'Waiting'}
              </span>
            </div>
          )
        })}
        <dl className="mt-0.5">
          <KV label="Spacing" value={spacing} />
        </dl>
        {done ? (
          <div
            className="nf-notice mt-3 flex items-start gap-2 px-3 py-2 text-[11px] leading-4"
            data-tone="live"
          >
            <Check className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>Right found · speakers {grille?.spacingM.toFixed(2)} m apart</span>
          </div>
        ) : phase === 'leftFound' ? (
          <div
            className="nf-notice mt-3 flex items-start gap-2 px-3 py-2 text-[11px] leading-4"
            data-tone="live"
          >
            <Check className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>Left found</span>
          </div>
        ) : (
          <div className="nf-notice mt-3 flex items-start gap-2 px-3 py-2 text-[11px] leading-4">
            <Volume2 className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>Clicks play quieter than the measurement sweeps.</span>
          </div>
        )}
      </Panel>
    </div>
  )
}
