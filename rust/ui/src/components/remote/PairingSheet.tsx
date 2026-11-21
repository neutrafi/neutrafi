import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import QRCode from 'qrcode'
import { Check, CircleAlert, Loader2, QrCode, Smartphone, Square, Wifi } from 'lucide-react'
import { Button } from '@/components/ui/button'
import * as api from '@/lib/api'
import { isTauri } from '@/lib/api'
import {
  simulateRemoteCapture,
  simulateRemotePhoneJoin,
  simulateRemotePlayback,
  simulateRemoteUploading,
} from '@/lib/mock'
import type { RemotePairing, RemoteSurveySnapshot, RemoteSurveyStatus } from '@/types'
import { cn } from '@/lib/utils'

export interface PairingSheetProps {
  /**
   * `survey` starts a desktop survey and tracks per-position capture status
   * (Calibrate). `pair` only pairs a phone (Settings › Remote). Both turn Remote
   * on if needed and show the same QR, code and countdown.
   */
  variant?: 'survey' | 'pair'
  /** Survey name shown on the phone; defaults to a neutral label. */
  name?: string
  /** Position count the desktop survey should use. */
  pointCount?: number
  outputRoute?: [number, number]
  /** Wizard draft this measurement belongs to, so a restart can resume it. */
  draftId?: string
  onClose: () => void
}

/** Backwards-compatible alias for the survey variant's props. */
export type PhoneHandoffProps = PairingSheetProps

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

function formatCode(code: string): string {
  return `${code.slice(0, 3)} ${code.slice(3)}`
}

function formatRemaining(seconds: number): string {
  const safe = Math.max(0, seconds)
  return `${Math.floor(safe / 60)}:${String(safe % 60).padStart(2, '0')}`
}

function statusLabel(point: RemoteSurveySnapshot['points'][number]): string {
  if (point.captured || point.phase === 'captured') return 'Captured'
  if (point.phase === 'playing') return 'Playing sweep…'
  if (point.phase === 'uploading') return 'Uploading…'
  if (point.phase === 'failed') return 'Retry'
  if (point.status === 'current') return 'Current'
  return 'Pending'
}

/**
 * The one phone pairing sheet (audit F-08). Calibrate's "Continue on phone"
 * and Settings › Remote both open it.
 *
 * In the survey variant (decision 5 = A + phone), opening the sheet turns Remote
 * on if needed, starts a desktop survey, arms a pairing window and shows the
 * real pairing URI/code. The panel polls `remote_survey_status`, so the
 * same component works with the Tauri backend and with the browser mock used
 * by Vitest/Playwright. Per-position capture status comes from the desktop
 * survey object; captures are deconvolved into room IRs there.
 */
export function PairingSheet({
  variant = 'survey',
  name = 'Phone measurement',
  pointCount = 9,
  outputRoute,
  draftId,
  onClose,
}: PairingSheetProps) {
  const surveyMode = variant === 'survey'
  const dialogRef = useRef<HTMLDivElement>(null)
  const previousFocus = useRef<HTMLElement | null>(null)
  const booted = useRef(false)
  const [status, setStatus] = useState<RemoteSurveyStatus | null>(null)
  const [pairing, setPairing] = useState<RemotePairing | null>(null)
  const [qr, setQr] = useState<{ uri: string; svg?: string; failed?: boolean } | null>(null)
  const [now, setNow] = useState(() => Date.now())
  const [busy, setBusy] = useState(true)
  const [error, setError] = useState<string | null>(null)

  const refresh = useCallback(async () => {
    const next = await api.remoteSurveyStatus()
    setStatus(next)
    if (next.pairing) setPairing(next.pairing)
    return next
  }, [])

  const start = useCallback(async () => {
    setBusy(true)
    setError(null)
    try {
      let next = await api.remoteSurveyStatus()
      if (!next.remote.enabled) {
        await api.remoteEnable()
      }
      if (surveyMode && !next.active) {
        next = await api.remoteSurveyStart(name, pointCount, outputRoute, draftId)
      } else if (!next.remote.enabled) {
        next = await api.remoteSurveyStatus()
      }
      setStatus(next)
      if (next.pairing) {
        setPairing(next.pairing)
        setNow(Date.now())
      } else {
        const startedPairing = await api.remotePairingStart()
        setPairing(startedPairing)
        setNow(Date.now())
      }
    } catch (startError) {
      setError(errorMessage(startError))
    } finally {
      setBusy(false)
    }
  }, [name, pointCount, outputRoute, draftId, surveyMode])

  const close = useCallback(async () => {
    try {
      if (surveyMode && status?.active) await api.remoteSurveyStop()
    } catch {
      // Closing the sheet must not trap the user if the backend is gone.
    }
    onClose()
  }, [onClose, status, surveyMode])

  useEffect(() => {
    if (booted.current) return
    booted.current = true
    void start()
  }, [start])

  useEffect(() => {
    previousFocus.current = document.activeElement as HTMLElement | null
    dialogRef.current?.querySelector<HTMLElement>('button')?.focus()
    return () => previousFocus.current?.focus()
  }, [])

  useEffect(() => {
    const timer = window.setInterval(() => {
      void refresh().catch(() => {
        // A transient poll failure leaves the last status visible.
      })
    }, 1_000)
    return () => window.clearInterval(timer)
  }, [refresh])

  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1_000)
    return () => window.clearInterval(timer)
  }, [])

  useEffect(() => {
    if (!pairing) return
    let cancelled = false
    void QRCode.toString(pairing.uri, {
      type: 'svg',
      margin: 1,
      width: 156,
      color: { dark: '#121413', light: '#ffffff' },
    })
      .then((svg) => {
        if (!cancelled) setQr({ uri: pairing.uri, svg })
      })
      .catch(() => {
        if (!cancelled) setQr({ uri: pairing.uri, failed: true })
      })
    return () => {
      cancelled = true
    }
  }, [pairing])

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault()
        void close()
        return
      }
      if (event.key !== 'Tab') return
      const focusable = dialogRef.current?.querySelectorAll<HTMLElement>(
        'button:not([disabled]), [href], input, select, textarea, [tabindex]:not([tabindex="-1"])',
      )
      if (!focusable || focusable.length === 0) return
      const first = focusable[0]
      const last = focusable[focusable.length - 1]
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault()
        last.focus()
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault()
        first.focus()
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [close])

  const survey = status?.survey
  const captured = survey?.captures.length ?? 0
  const total = survey?.pointCount ?? pointCount
  const remaining = pairing ? Math.ceil((pairing.expiresAtMs - now) / 1_000) : 0
  const activePairing = pairing && remaining > 0 ? pairing : null
  const completed = survey?.completed ?? false
  const phoneJoined = survey?.phoneJoined ?? false
  const currentPoint = survey?.points.find((point) => point.status === 'current')
  // Live authenticated connection, from the remote server, before the survey join.
  const phoneConnected = (status?.remote.connectedPhones ?? 0) > 0

  const connection = useMemo(() => {
    if (completed) {
      return {
        icon: Check,
        color: 'var(--nf-color-feedback-live)',
        surface: 'var(--nf-color-feedback-live-surface)',
        title: 'Measurement complete',
        copy: 'Every point reached the desktop and was converted to a room impulse response.',
        label: 'Complete',
        spin: false,
      }
    }
    if (phoneJoined) {
      return {
        icon: Check,
        color: 'var(--nf-color-feedback-live)',
        surface: 'var(--nf-color-feedback-live-surface)',
        title: isTauri ? 'Phone connected' : 'Pixel 8 connected',
        copy: currentPoint
          ? `The phone is guiding point ${currentPoint.label} · ${currentPoint.note}.`
          : 'The phone joined the measurement and is waiting for the next capture.',
        label: 'Paired',
        spin: false,
      }
    }
    if (!surveyMode && phoneConnected) {
      return {
        icon: Check,
        color: 'var(--nf-color-feedback-live)',
        surface: 'var(--nf-color-feedback-live-surface)',
        title: 'Phone connected',
        copy: 'Your phone is paired with this Mac. You can close this sheet.',
        label: 'Paired',
        spin: false,
      }
    }
    if (busy) {
      return {
        icon: Loader2,
        color: 'var(--nf-color-feedback-measuring)',
        surface: 'var(--nf-color-feedback-measuring-surface)',
        title: surveyMode ? 'Starting the measurement…' : 'Turning Remote on…',
        copy: surveyMode
          ? 'Turning Remote on and telling the desktop which positions to expect.'
          : 'Remote listens on your local network only while it is on.',
        label: 'Starting',
        spin: true,
      }
    }
    if (phoneConnected) {
      return {
        icon: Loader2,
        color: 'var(--nf-color-feedback-measuring)',
        surface: 'var(--nf-color-feedback-measuring-surface)',
        title: isTauri ? 'Phone connected' : 'Pixel 8 connected',
        copy: 'The phone is connected to this Mac and waiting to join the measurement.',
        label: 'Connected',
        spin: true,
      }
    }
    return {
      icon: Loader2,
      color: 'var(--nf-color-feedback-measuring)',
      surface: 'var(--nf-color-feedback-measuring-surface)',
      title: 'Waiting for your phone…',
      copy: 'Keep this sheet open. The code expires when the phone connects.',
      label: 'Waiting',
      spin: true,
    }
  }, [busy, completed, currentPoint, phoneConnected, phoneJoined, surveyMode])
  const StatusIcon = connection.icon

  const newCode = async () => {
    setError(null)
    try {
      const next = await api.remotePairingStart()
      setPairing(next)
      setNow(Date.now())
    } catch (codeError) {
      setError(errorMessage(codeError))
    }
  }

  const simulateJoin = async () => {
    simulateRemotePhoneJoin()
    await refresh().catch((refreshError) => setError(errorMessage(refreshError)))
  }

  const simulateSweep = async () => {
    simulateRemotePlayback()
    await refresh().catch((refreshError) => setError(errorMessage(refreshError)))
  }

  const simulateUpload = async () => {
    simulateRemoteUploading()
    await refresh().catch((refreshError) => setError(errorMessage(refreshError)))
  }

  const simulateCapture = async () => {
    simulateRemoteCapture()
    await refresh().catch((refreshError) => setError(errorMessage(refreshError)))
  }

  return (
    <div className="fixed inset-0 z-[var(--nf-z-dialog)] flex items-center justify-center p-4">
      <div
        className="absolute inset-0 bg-[var(--nf-color-surface-scrim)]"
        onClick={() => void close()}
        aria-hidden="true"
      />
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby="phone-handoff-title"
        aria-describedby="phone-handoff-copy"
        data-testid="phone-handoff-sheet"
        className="relative z-10 max-h-[calc(100vh-2rem)] w-full max-w-[680px] overflow-y-auto rounded-dialog border border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-overlay)] p-5 shadow-overlay"
      >
        <div className="flex items-start gap-2">
          <QrCode className="mt-0.5 h-5 w-5 text-[var(--accent)]" aria-hidden="true" />
          <div className="min-w-0 flex-1">
            <h2 id="phone-handoff-title" className="text-[17px] font-semibold leading-6">
              {surveyMode ? 'Continue on phone' : 'Pair a phone'}
            </h2>
            <p
              id="phone-handoff-copy"
              className="mt-0.5 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]"
            >
              {surveyMode
                ? 'Use your phone as the measurement microphone. Positions and captures stay on your local network. The phone measurement measures the summed response of the selected output pair.'
                : 'Turns Remote on if needed, then shows a one-use code. Same Wi-Fi only; there is no cloud relay or account.'}
            </p>
          </div>
          <button
            type="button"
            onClick={() => void close()}
            aria-label={surveyMode ? 'Close phone hand-off' : 'Close pairing'}
            className="inline-flex h-7 w-7 items-center justify-center rounded-control text-[var(--nf-color-text-tertiary)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]"
          >
            <span aria-hidden="true">×</span>
          </button>
        </div>

        {error ? (
          <div
            role="alert"
            className="mt-3 flex items-start gap-2 rounded-field border border-[var(--nf-color-feedback-warning)] bg-[var(--nf-color-feedback-warning-surface)] px-3 py-2"
            data-testid="phone-handoff-error"
          >
            <CircleAlert
              className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[var(--nf-color-feedback-warning)]"
              aria-hidden="true"
            />
            <div className="min-w-0 flex-1">
              <p className="text-[10px] leading-4 text-[var(--nf-color-feedback-warning)]">
                {error}
              </p>
              <button
                type="button"
                className="mt-1 font-mono text-[10px] font-semibold text-[var(--nf-color-feedback-warning)] underline"
                onClick={() => void start()}
              >
                Retry
              </button>
            </div>
          </div>
        ) : null}

        <div className="mt-4 flex flex-col gap-4 sm:flex-row">
          <div className="relative shrink-0 self-start rounded-field border border-[var(--nf-color-border-strong)] bg-white p-2">
            <div
              className="flex h-[156px] w-[156px] items-center justify-center"
              data-testid="phone-handoff-qr"
              aria-label="Phone pairing QR code"
            >
              {qr?.uri === activePairing?.uri && qr?.svg ? (
                <div
                  className="h-full w-full [&>svg]:h-full [&>svg]:w-full"
                  // Generated locally from this desktop's pairing URI.
                  dangerouslySetInnerHTML={{ __html: qr.svg }}
                />
              ) : qr?.uri === activePairing?.uri && qr?.failed ? (
                <span className="px-3 text-center font-mono text-[10px] text-black/70">
                  QR unavailable. Enter the code.
                </span>
              ) : (
                <span className="font-mono text-[10px] text-black/60">Rendering QR…</span>
              )}
            </div>
          </div>

          <div className="min-w-0 flex-1">
            <p className="nf-eyebrow">Pairing code</p>
            <p
              className="font-mono text-[30px] font-semibold leading-9 tabular-nums"
              data-testid="phone-handoff-code"
            >
              {activePairing ? formatCode(activePairing.code) : '— — —'}
            </p>
            <p
              className="mt-1 text-[11px] text-[var(--nf-color-text-secondary)]"
              aria-live="polite"
              data-testid="phone-handoff-countdown"
            >
              {activePairing
                ? `Expires in ${formatRemaining(remaining)}`
                : 'Arming a new pairing code…'}
            </p>
            <Button
              variant="ghost"
              size="xs"
              className="mt-1"
              onClick={() => void newCode()}
              disabled={busy}
            >
              New code
            </Button>
            <ol className="mt-3 space-y-1.5">
              {[
                'On the phone: Calibrate → Pair with desktop',
                'Type the code or scan the QR',
                surveyMode
                  ? 'Hold the phone at ear height and capture each point'
                  : 'The phone appears under Paired phones',
              ].map((step, index) => (
                <li key={step} className="flex items-start gap-2 text-[10px] leading-4">
                  <span className="mt-0.5 flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded-full bg-[var(--nf-color-surface-sunken)] font-mono text-[10px]">
                    {index + 1}
                  </span>
                  <span className="text-[var(--nf-color-text-secondary)]">{step}</span>
                </li>
              ))}
            </ol>
          </div>
        </div>

        <div className={cn('mt-4 grid gap-3', surveyMode && 'sm:grid-cols-2')}>
          {surveyMode ? (
            <section
              className="rounded-field border border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-surface-sunken)] px-3 py-2"
              aria-labelledby="phone-capture-status"
            >
              <div className="flex items-center justify-between gap-2">
                <p id="phone-capture-status" className="nf-eyebrow">
                  Capture status
                </p>
                <span
                  className="rounded-full px-2 py-0.5 font-mono text-[10px] font-semibold"
                  data-testid="phone-handoff-count"
                  style={{ background: connection.surface, color: connection.color }}
                >
                  {captured} / {total} captured
                </span>
              </div>
              <ol className="mt-2 space-y-1">
                {(survey?.points ?? []).map((point) => (
                  <li
                    key={point.id}
                    data-testid={`phone-position-${point.label}`}
                    className="flex items-center gap-2 text-[10px] leading-4"
                  >
                    <span
                      className={cn(
                        'flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded-full border font-mono text-[10px]',
                        point.captured
                          ? 'border-[var(--nf-color-feedback-live)] bg-[var(--nf-color-feedback-live-surface)] text-[var(--nf-color-feedback-live)]'
                          : point.status === 'current'
                            ? 'border-[var(--nf-color-feedback-measuring)] text-[var(--nf-color-feedback-measuring)]'
                            : 'border-[var(--nf-color-border-default)] text-[var(--nf-color-text-tertiary)]',
                      )}
                    >
                      {point.captured ? '✓' : point.label}
                    </span>
                    <span className="min-w-0 flex-1 truncate text-[var(--nf-color-text-secondary)]">
                      Point {point.label} · {point.note}
                    </span>
                    <span
                      className={cn(
                        'shrink-0 font-mono text-[10px]',
                        point.captured
                          ? 'text-[var(--nf-color-feedback-live)]'
                          : point.status === 'current'
                            ? 'text-[var(--nf-color-feedback-measuring)]'
                            : 'text-[var(--nf-color-text-tertiary)]',
                      )}
                    >
                      {statusLabel(point)}
                    </span>
                  </li>
                ))}
                {!survey ? (
                  <li className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                    Starting the measurement…
                  </li>
                ) : null}
              </ol>
            </section>
          ) : null}

          <section className="rounded-field border border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-surface-sunken)] px-3 py-2">
            <p className="nf-eyebrow">Phone</p>
            <div className="mt-2 flex items-start gap-2">
              <StatusIcon
                className={cn('mt-0.5 h-4 w-4', connection.spin && 'animate-spin')}
                style={{ color: connection.color }}
                aria-hidden="true"
              />
              <div className="min-w-0">
                <p className="text-[11px] font-semibold" data-testid="phone-handoff-connection">
                  {connection.title}
                </p>
                <p className="text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
                  {connection.copy}
                </p>
              </div>
            </div>
            <div className="mt-3 flex items-start gap-2 rounded-field border border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-surface-base)] px-2.5 py-2">
              <Wifi
                className="mt-0.5 h-3.5 w-3.5 text-[var(--nf-color-text-secondary)]"
                aria-hidden="true"
              />
              <div className="min-w-0">
                <p className="text-[10px] font-semibold">Local network only</p>
                <p className="text-[10px] leading-4 text-[var(--nf-color-text-secondary)]">
                  No cloud, account or telemetry. Raw phone audio is not kept after the point is
                  deconvolved.
                </p>
              </div>
            </div>
            <p className="mt-2 rounded-field bg-[var(--nf-color-feedback-warning-surface)] px-2 py-1 text-[10px] leading-4 text-[var(--nf-color-feedback-warning)]">
              Phone mics are not reference-grade. Use a calibrated mic for correction you keep.
            </p>
          </section>
        </div>

        <div className="mt-4 flex flex-wrap items-center justify-between gap-2 border-t border-[var(--nf-color-border-subtle)] pt-3">
          <span
            className="rounded-full px-2 py-0.5 font-mono text-[10px] font-semibold"
            style={{ background: connection.surface, color: connection.color }}
          >
            {connection.label}
          </span>
          <div className="flex flex-wrap items-center gap-2">
            {surveyMode && !isTauri && survey && !phoneJoined ? (
              <Button variant="secondary" size="sm" onClick={() => void simulateJoin()}>
                <Smartphone className="h-3.5 w-3.5" aria-hidden="true" />
                Simulate pairing
              </Button>
            ) : null}
            {surveyMode && !isTauri && survey && phoneJoined && !completed ? (
              <>
                <Button variant="secondary" size="sm" onClick={() => void simulateSweep()}>
                  Simulate sweep
                </Button>
                <Button variant="secondary" size="sm" onClick={() => void simulateUpload()}>
                  Simulate upload
                </Button>
                <Button variant="secondary" size="sm" onClick={() => void simulateCapture()}>
                  Simulate capture
                </Button>
              </>
            ) : null}
            {surveyMode && status?.active ? (
              <Button variant="ghost" size="sm" onClick={() => void close()}>
                <Square className="h-3 w-3" aria-hidden="true" />
                Stop measurement
              </Button>
            ) : null}
            {!surveyMode ? (
              <Button size="sm" onClick={() => void close()}>
                Done
              </Button>
            ) : phoneJoined || completed ? (
              <Button size="sm" onClick={() => void close()}>
                Continue on desktop
              </Button>
            ) : (
              <Button variant="secondary" size="sm" onClick={() => void close()}>
                Use desktop mic
              </Button>
            )}
          </div>
        </div>
      </div>
    </div>
  )
}
