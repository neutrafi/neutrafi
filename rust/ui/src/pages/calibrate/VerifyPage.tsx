import { useEffect, useMemo, useRef, useState } from 'react'
import { AlertTriangle, ArrowLeft, Check, RotateCcw, ShieldCheck } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { ResponseCurve } from '@/components/ResponseCurve'
import {
  buildVerification,
  formatAge,
  loadRoomProfile,
  mockRoomCurve,
  saveRoomProfile,
  type SavedRoomProfile,
  type VerificationOutcome,
  type VerificationResult,
} from '@/lib/survey'
import { cn } from '@/lib/utils'

function RoomVerifyScorecard({
  result,
  onAccept,
  onRerun,
}: {
  result: VerificationResult
  onAccept: () => void
  onRerun: () => void
}) {
  const tone =
    result.outcome === 'pass'
      ? {
          color: 'var(--nf-color-feedback-live)',
          surface: 'var(--nf-color-feedback-live-surface)',
          label: 'Verified',
        }
      : result.outcome === 'marginal'
        ? {
            color: 'var(--nf-color-feedback-warning)',
            surface: 'var(--nf-color-feedback-warning-surface)',
            label: 'Marginal',
          }
        : {
            color: 'var(--nf-color-feedback-danger)',
            surface: 'var(--nf-color-feedback-danger-surface)',
            label: 'Failed',
          }
  return (
    <section className="nf-card p-4" aria-labelledby="verify-scorecard-title">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <div>
          <p className="nf-eyebrow">Scorecard</p>
          <h2 id="verify-scorecard-title" className="mt-1 text-[15px] font-semibold">
            Before → after
          </h2>
        </div>
        <span
          className="inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 font-mono text-[10px] font-semibold"
          style={{ background: tone.surface, color: tone.color }}
          data-testid="verify-role-outcome"
        >
          <span className="h-1 w-1 rounded-full bg-current" aria-hidden="true" />
          {tone.label}
        </span>
      </div>
      <div className="mt-2 flex items-baseline gap-2">
        <span
          className="font-mono text-[30px] font-medium tabular-nums"
          style={{ color: tone.color }}
        >
          {result.rmsAfterDb.toFixed(1)}
        </span>
        <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">dB RMS</span>
        <span className="ml-auto font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
          was {result.rmsBeforeDb.toFixed(1)} dB · 0.5–10 kHz
        </span>
      </div>
      <dl className="mt-2">
        {result.rows.map((row) => (
          <div
            key={row.label}
            className="flex items-baseline justify-between gap-3 border-b border-[var(--nf-color-border-subtle)] py-1.5 last:border-b-0"
          >
            <dt className="text-[10px] text-[var(--nf-color-text-secondary)]">{row.label}</dt>
            <dd className="font-mono text-[10px] tabular-nums">
              {row.before} → {row.after}
            </dd>
          </div>
        ))}
      </dl>
      <p
        className="mt-3 rounded-field px-2.5 py-2 text-[10px] leading-4"
        style={{ background: tone.surface, color: tone.color }}
      >
        {result.note}
      </p>
      <div className="mt-3 flex flex-wrap gap-2">
        <Button size="sm" onClick={onAccept}>
          <Check className="h-3.5 w-3.5" aria-hidden="true" />
          Accept
        </Button>
        <Button variant="secondary" size="sm" onClick={onRerun}>
          <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
          Re-run
        </Button>
        <Button variant="ghost" size="sm">
          Report
        </Button>
      </div>
    </section>
  )
}

/** S-CAL-VERIFY — one-point quick re-verify and the full check. */
export function VerifyPage({ onBack }: { onBack: () => void }) {
  const initialProfile = useMemo(() => loadRoomProfile(), [])
  const [profile, setProfile] = useState<SavedRoomProfile | null>(initialProfile)
  const [phase, setPhase] = useState<'idle' | 'running' | 'result'>('idle')
  const [progress, setProgress] = useState(0)
  const [outcome, setOutcome] = useState<VerificationOutcome>('pass')
  const [result, setResult] = useState<VerificationResult | null>(null)
  const [mode, setMode] = useState<'quick' | 'full'>('quick')
  const [accepted, setAccepted] = useState(false)
  const timer = useRef<ReturnType<typeof setInterval> | null>(null)

  useEffect(
    () => () => {
      if (timer.current) clearInterval(timer.current)
    },
    [],
  )

  const room = profile ?? initialProfile

  const start = (nextMode: 'quick' | 'full') => {
    if (timer.current) clearInterval(timer.current)
    setMode(nextMode)
    setPhase('running')
    setProgress(0)
    setAccepted(false)
    setResult(null)
    let step = 0
    const total = nextMode === 'quick' ? 12 : 22
    timer.current = setInterval(() => {
      step += 1
      setProgress(Math.round((step / total) * 100))
      if (step >= total) {
        if (timer.current) clearInterval(timer.current)
        timer.current = null
        setResult(
          buildVerification(outcome, {
            latencyMs: profile?.latencyMs,
            rt60S: profile?.rt60S,
          }),
        )
        setPhase('result')
      }
    }, 70)
  }

  const accept = () => {
    if (!profile || !result) return
    const next: SavedRoomProfile = {
      ...profile,
      verifiedAt: Date.now(),
      rmsDb: result.rmsAfterDb,
      stale: result.outcome === 'fail',
    }
    setProfile(next)
    saveRoomProfile(next)
    setAccepted(true)
  }

  const outcomes: ReadonlyArray<{ value: VerificationOutcome; label: string }> = [
    { value: 'pass', label: 'Pass' },
    { value: 'marginal', label: 'Marginal' },
    { value: 'fail', label: 'Fail' },
  ]

  return (
    <div className="nf-page">
      <Button variant="ghost" size="sm" onClick={onBack}>
        <ArrowLeft className="h-3.5 w-3.5" aria-hidden="true" />
        Calibrate
      </Button>
      <div className="mt-2">
        <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">Verify</h1>
        <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
          Verify a saved room profile with the same output and microphone. Quiet room, mic at ear
          height.
        </p>
      </div>

      {room?.stale && (
        <div
          className="mt-4 flex items-start gap-2 rounded-panel border border-[var(--nf-color-feedback-warning)] bg-[var(--nf-color-feedback-warning-surface)] px-3 py-2"
          role="status"
        >
          <AlertTriangle
            className="mt-0.5 h-4 w-4 shrink-0 text-[var(--nf-color-feedback-warning)]"
            aria-hidden="true"
          />
          <div>
            <p className="text-[11px] font-semibold text-[var(--nf-color-feedback-warning)]">
              Room changed
            </p>
            <p className="text-[10px] leading-4 text-[var(--nf-color-text-secondary)]">
              The drift fingerprint moved since the last measurement. Quick re-verify one point, or run a
              new measurement if the furniture moved.
            </p>
          </div>
        </div>
      )}

      {!profile ? (
        <div className="mt-5 rounded-panel border border-dashed border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-raised)] p-6">
          <h2 className="text-[16px] font-semibold">No room profile to verify.</h2>
          <p className="mt-1 text-[12px] text-[var(--nf-color-text-secondary)]">
            Measure your room first; verification compares against a saved baseline.
          </p>
          <Button className="mt-3" size="sm" onClick={onBack}>
            Measure your room
          </Button>
        </div>
      ) : (
        <div className="mt-4 grid gap-4 lg:grid-cols-[minmax(0,0.9fr)_minmax(0,1.3fr)]">
          <div className="flex flex-col gap-4">
            <section className="nf-card p-4" aria-labelledby="verify-profile-title">
              <div className="flex items-baseline justify-between gap-2">
                <div>
                  <p className="nf-eyebrow">Saved profile</p>
                  <h2 id="verify-profile-title" className="mt-1 text-[15px] font-semibold">
                    {profile.name}
                  </h2>
                </div>
                <ShieldCheck
                  className="h-4 w-4 text-[var(--nf-color-feedback-live)]"
                  aria-hidden="true"
                />
              </div>
              <dl className="mt-2">
                {[
                  ['Last verified', formatAge(profile.verifiedAt)],
                  ['Points', `${profile.points} points · ${profile.activePoints} active`],
                  ['RMS', `${profile.rmsDb.toFixed(1)} dB`],
                  ['RT60', `${profile.rt60S.toFixed(2)} s`],
                  ['Latency', `${profile.latencyMs.toFixed(1)} ms`],
                  ['Safety gain', `${profile.safetyGainDb.toFixed(1)} dB`],
                ].map(([label, value]) => (
                  <div
                    key={label}
                    className="flex items-baseline justify-between gap-3 border-b border-[var(--nf-color-border-subtle)] py-1.5 last:border-b-0"
                  >
                    <dt className="text-[10px] text-[var(--nf-color-text-secondary)]">{label}</dt>
                    <dd className="font-mono text-[10px] tabular-nums">{value}</dd>
                  </div>
                ))}
              </dl>
              <div className="mt-3 flex flex-col gap-2">
                <Button
                  size="sm"
                  onClick={() => start('quick')}
                  disabled={phase === 'running'}
                  data-testid="quick-reverify"
                >
                  Quick re-verify · 1 point, ~40 s
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => start('full')}
                  disabled={phase === 'running'}
                >
                  Full verification · 3 points, ~3 min
                </Button>
              </div>
              <p className="mt-2 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
                Quick re-verify uses one held-out point at the seat. The microphone and output must
                match the profile.
              </p>
            </section>

            <section className="nf-card p-4" aria-labelledby="verify-mock-title">
              <p className="nf-eyebrow">Mock outcome</p>
              <h2 id="verify-mock-title" className="mt-1 text-[13px] font-semibold">
                Result state to review
              </h2>
              <div className="mt-2 flex gap-1.5">
                {outcomes.map((item) => (
                  <button
                    key={item.value}
                    type="button"
                    aria-pressed={outcome === item.value}
                    onClick={() => setOutcome(item.value)}
                    className={cn(
                      'rounded-chip border px-2 py-1 text-[10px] font-medium transition-colors',
                      outcome === item.value
                        ? 'border-[var(--nf-color-text-primary)] bg-[var(--nf-color-text-primary)] text-[var(--nf-color-surface-base)]'
                        : 'border-[var(--nf-color-border-default)] text-[var(--nf-color-text-secondary)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
                    )}
                  >
                    {item.label}
                  </button>
                ))}
              </div>
              <p className="mt-2 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
                Changing this only picks which designed scorecard to show. No audio is measured in
                the browser preview.
              </p>
            </section>
          </div>

          <div className="flex flex-col gap-4">
            {phase === 'running' && (
              <section className="nf-card p-4" aria-labelledby="verify-running-title">
                <div className="flex items-baseline justify-between">
                  <h2 id="verify-running-title" className="text-[15px] font-semibold">
                    Running {mode === 'quick' ? 'quick re-verify' : 'full verification'}
                  </h2>
                  <span className="font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
                    {progress}%
                  </span>
                </div>
                <div
                  className="nf-meter-track mt-3 h-2.5"
                  role="progressbar"
                  aria-label="Verification progress"
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={progress}
                >
                  <span
                    className="absolute bottom-px left-px top-px rounded-[2px] bg-[var(--nf-color-feedback-measuring)]"
                    style={{ width: `calc(${progress}% - 2px)` }}
                  />
                </div>
                <p className="mt-2 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                  {mode === 'quick' ? 'Point 1 of 1' : 'Point 1 of 3'} · listening for the sweep ·
                  do not move the mic
                </p>
                <Button
                  className="mt-3"
                  variant="secondary"
                  size="sm"
                  onClick={() => setPhase('idle')}
                >
                  Cancel
                </Button>
              </section>
            )}

            {phase === 'result' && result && (
              <RoomVerifyScorecard result={result} onAccept={accept} onRerun={() => start(mode)} />
            )}

            {phase === 'idle' && (
              <section className="nf-card p-4" aria-labelledby="verify-idle-title">
                <h2 id="verify-idle-title" className="text-[15px] font-semibold">
                  Result appears here
                </h2>
                <p className="mt-1 text-[11px] leading-5 text-[var(--nf-color-text-secondary)]">
                  Quick re-verify one point, then read RMS deviation, spatial variance, RT60,
                  latency and clipping against the saved baseline. Accepting updates the profile
                  confidence and date.
                </p>
                <p className="mt-2 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
                  A below-threshold result is shown, never hidden. Fail offers “Keep previous”.
                </p>
              </section>
            )}

            <section className="nf-card p-4" aria-labelledby="verify-curve-title">
              <div className="flex items-baseline justify-between gap-2">
                <h2 id="verify-curve-title" className="text-[15px] font-semibold">
                  Response overlay
                </h2>
                <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                  before · target · after
                </span>
              </div>
              <div className="mt-3">
                <ResponseCurve
                  measured={mockRoomCurve('before')}
                  target={mockRoomCurve('target')}
                  response={mockRoomCurve('after')}
                  height={232}
                  showLegend
                  ariaLabel="Verification response before, target and after"
                />
              </div>
              {accepted && (
                <p
                  role="status"
                  className="mt-2 flex items-center gap-1.5 rounded-field bg-[var(--nf-color-feedback-live-surface)] px-2.5 py-2 text-[10px] text-[var(--nf-color-feedback-live)]"
                >
                  <Check className="h-3 w-3" aria-hidden="true" />
                  Verified · profile confidence and date updated.
                </p>
              )}
            </section>
          </div>
        </div>
      )}
    </div>
  )
}
