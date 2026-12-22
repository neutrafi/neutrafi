import type { KeyboardEvent } from 'react'
import { Switch } from '@/components/ui/switch'
import { useCorrection } from '@/hooks/useCorrection'
import { useMainSwitch } from '@/hooks/useMainSwitch'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import { blockedByOutput, correctionStatus } from '@/lib/correctionStatus'
import { LIVE_CORRECTION_UNAVAILABLE } from '@/lib/hostApi'
import { cn } from '@/lib/utils'

interface CorrectionControlsProps {
  className?: string
  compact?: boolean
  profileLabel?: string
}

/** Shown when a correction callback hit an internal error. Matches the desktop's group notice. */
export const CORRECTION_FAULT_MESSAGE =
  'Correction stopped after an internal error. Audio is playing uncorrected. Restart correction to try again.'

/**
 * The single correction control model: one Correction switch, one
 * Hold-to-bypass button (pointer hold, Space/Enter/B hold) and one status word.
 * Turning Correction on also starts the system-audio path when it is idle, so
 * no second "Start" or "Processing" control is needed anywhere.
 */
export function CorrectionControls({
  className,
  compact = false,
  profileLabel = 'speaker & room',
}: CorrectionControlsProps) {
  const {
    enabled,
    bypassed,
    latched,
    error: correctionError,

    beginBypass,
    endBypass,
    releaseBypass,
  } = useCorrection()
  const { audio, busy, error, start, restart } = useSystemAudio()
  const { canRun, perms, turn } = useMainSwitch()
  const faulted = audio.correctionFaulted === true
  const steppedAside = audio.steppedAside === true
  const effectState = audio.effectState ?? ''
  const effectFault =
    effectState === 'refused' || effectState === 'fault' || effectState === 'not_loaded'
  const faultText = effectFault ? audio.message : CORRECTION_FAULT_MESSAGE

  const onKeyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (event.key !== ' ' && event.key !== 'Enter') return
    event.preventDefault()
    if (!event.repeat) beginBypass()
  }
  const onKeyUp = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (event.key !== ' ' && event.key !== 'Enter') return
    event.preventDefault()
    endBypass()
  }

  const status = correctionStatus({
    enabled,
    bypassed,
    running: audio.running,
    faulted,
    steppedAside,
  })
  const pathIdle = enabled && !audio.running && !blockedByOutput(effectState)

  const statusLine = compact ? (
    <p
      role="status"
      aria-live="polite"
      className={cn(
        'mt-1 font-mono text-[10px] leading-4',
        !enabled || !audio.running || faulted
          ? 'text-[var(--nf-color-feedback-warning)]'
          : bypassed
            ? 'text-[var(--nf-color-text-primary)]'
            : 'text-[var(--nf-color-text-secondary)]',
      )}
      data-testid="correction-status"
    >
      {status.label}
    </p>
  ) : (
    // Design 28 master card: "On · Studio room" under the Correction label.
    <p
      role="status"
      aria-live="polite"
      className={cn(
        'mt-0.5 text-[12.5px] leading-4',
        !enabled || !audio.running || faulted
          ? 'text-[var(--nf-color-feedback-warning)]'
          : bypassed
            ? 'font-medium text-[var(--nf-color-text-primary)]'
            : 'text-[var(--nf-color-text-secondary)]',
      )}
      data-testid="correction-status"
    >
      {status.tone === 'live' ? `${status.label} · ${profileLabel}` : status.label}
    </p>
  )

  const bypassButton = (
    <button
      type="button"
      disabled={!enabled}
      aria-pressed={bypassed}
      aria-keyshortcuts="B"
      aria-describedby="bypass-hint"
      data-testid="bypass-button"
      onPointerDown={beginBypass}
      onPointerUp={endBypass}
      onPointerLeave={endBypass}
      onPointerCancel={endBypass}
      onKeyDown={onKeyDown}
      onKeyUp={onKeyUp}
      onClick={(event) => {
        // Assistive-tech activation (no pointer, no key events) toggles the latch.
        if (event.detail !== 0) return
        if (bypassed) releaseBypass()
        else beginBypass()
      }}
      className={cn(
        'inline-flex min-w-0 items-center justify-center whitespace-nowrap font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-45',
        compact
          ? cn(
              'h-7 flex-1 rounded-full px-3 text-[12px]',
              bypassed ? 'nf-accent-fill' : 'nf-control text-foreground',
            )
          : cn(
              'h-12 w-full gap-2.5 rounded-full px-5 text-[14px] font-semibold',
              bypassed ? 'nf-accent-fill' : 'nf-control text-foreground',
            ),
      )}
    >
      {latched ? 'Bypassed · press to restore' : bypassed ? 'Bypassed' : 'Hold to bypass'}
      {!compact && (
        <span className="nf-keycap" aria-hidden="true">
          B
        </span>
      )}
    </button>
  )

  return (
    <div className={cn('flex flex-col', className)}>
      <div className="flex items-center justify-between gap-3">
        <div className="min-w-0">
          <label
            htmlFor="correction-enabled"
            className={cn(
              compact ? 'text-[12px] font-medium' : 'block text-[15px] font-semibold leading-5',
              enabled ? 'text-foreground' : 'text-[var(--nf-color-text-tertiary)]',
            )}
          >
            Correction
          </label>
          {!compact && statusLine}
        </div>
        <Switch
          id="correction-enabled"
          checked={enabled}
          // Without live correction the switch can still turn an enabled Correction off.
          disabled={!canRun && !enabled}
          onCheckedChange={(next) => void turn(next)}
          aria-label="Correction"
          data-testid="correction-switch"
          className={
            compact
              ? undefined
              : 'h-7 w-12 [&>span[data-state=checked]]:translate-x-[22px] [&>span]:h-6 [&>span]:w-6'
          }
        />
      </div>

      {compact && statusLine}

      {correctionError && (
        <p role="alert" className="nf-note mt-2" data-tone="danger" data-testid="correction-error">
          {correctionError}
        </p>
      )}

      {faulted && (
        <p role="alert" className="nf-note mt-2" data-tone="danger" data-testid="correction-fault">
          {faultText}{' '}
          <button
            type="button"
            disabled={busy}
            onClick={() => void restart()}
            data-testid="correction-restart"
            className="text-[var(--accent-focus)] hover:underline disabled:opacity-60"
          >
            {busy ? 'Restarting…' : 'Restart correction'}
          </button>
        </p>
      )}

      {(effectState === 'ready' || effectState === 'unsupported_format') && (
        <p
          role="status"
          className={cn(
            'font-mono text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]',
            !compact && 'mt-1 text-[11px]',
          )}
          data-testid="effect-message"
        >
          {audio.message}
        </p>
      )}

      {perms !== null && !canRun && (
        <p
          className={cn(
            'font-mono text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]',
            !compact && 'mt-1 text-[11px]',
          )}
          data-testid="correction-unavailable"
        >
          {LIVE_CORRECTION_UNAVAILABLE}
        </p>
      )}

      {pathIdle && perms !== null && canRun && (
        <p
          className={cn(
            'font-mono text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]',
            !compact && 'mt-1 text-[11px]',
          )}
        >
          {audio.starting
            ? `${audio.message} `
            : error
              ? 'Audio failed · '
              : 'System audio idle · '}
          {error && !audio.starting && <span className="block">{error}</span>}
          <button
            type="button"
            disabled={busy}
            onClick={() => void start()}
            data-testid="audio-start"
            className="text-[var(--accent-focus)] hover:underline disabled:opacity-60"
          >
            {busy ? 'Starting…' : error ? 'Retry' : 'Start'}
          </button>
        </p>
      )}

      {compact ? (
        <div className="mt-2 flex items-center gap-2">
          {bypassButton}
          <span className="nf-keycap" aria-hidden="true">
            B
          </span>
        </div>
      ) : (
        <div className="mt-6">{bypassButton}</div>
      )}
      {!enabled && (
        <p className="mt-1.5 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Turn Correction on to bypass.
        </p>
      )}
      <span id="bypass-hint" className="sr-only">
        Hold the button or the B key to bypass. Hold longer than half a second to keep it bypassed,
        then press again to restore. Correction stays on.
      </span>
    </div>
  )
}
