import type { KeyboardEvent } from 'react'
import { Switch } from '@/components/ui/switch'
import { useCorrection } from '@/hooks/useCorrection'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import { cn } from '@/lib/utils'

interface CorrectionControlsProps {
  className?: string
  compact?: boolean
  profileLabel?: string
}

/** The one status word for the correction state. */
export function correctionStatusWord(enabled: boolean, bypassed: boolean): string {
  if (!enabled) return 'Correction off'
  return bypassed ? 'Bypassed' : 'Correction on'
}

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
  const { enabled, bypassed, latched, setEnabled, beginBypass, endBypass, releaseBypass } =
    useCorrection()
  const { audio, busy, error, start } = useSystemAudio()

  const onSwitch = (next: boolean) => {
    setEnabled(next)
    if (next && !audio.running) void start()
  }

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

  const status = correctionStatusWord(enabled, bypassed)
  const pathIdle = enabled && !audio.running

  return (
    <div className={cn('flex flex-col', className)}>
      <div className="flex items-center justify-between gap-3">
        <label
          htmlFor="correction-enabled"
          className={cn(
            'font-medium',
            compact ? 'text-[12px]' : 'text-[13px]',
            enabled ? 'text-foreground' : 'text-[var(--nf-color-text-tertiary)]',
          )}
        >
          Correction
        </label>
        <Switch
          id="correction-enabled"
          checked={enabled}
          onCheckedChange={onSwitch}
          aria-label="Correction"
          data-testid="correction-switch"
        />
      </div>

      <p
        role="status"
        aria-live="polite"
        className={cn(
          'mt-1 font-mono text-[10px] leading-4',
          !enabled
            ? 'text-[var(--nf-color-feedback-warning)]'
            : bypassed
              ? 'text-[var(--nf-color-text-primary)]'
              : 'text-[var(--nf-color-text-secondary)]',
        )}
        data-testid="correction-status"
      >
        {status}
        {enabled && !bypassed && !compact ? ` · ${profileLabel}` : ''}
      </p>

      {pathIdle && (
        <p className="font-mono text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
          {error ? 'Audio failed · ' : compact ? 'Audio idle · ' : 'System audio idle · '}
          <button
            type="button"
            disabled={busy}
            onClick={() => void start()}
            data-testid="audio-start"
            className="text-[var(--accent)] hover:underline disabled:opacity-60"
          >
            {busy ? 'Starting…' : error ? 'Retry' : 'Start'}
          </button>
        </p>
      )}

      <div className="mt-2 flex items-center gap-2">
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
            'inline-flex min-w-0 items-center justify-center whitespace-nowrap rounded-control border px-3 text-[12px] font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-45',
            compact ? 'h-7 flex-1' : 'h-8',
            bypassed
              ? 'border-transparent bg-primary text-primary-foreground hover:bg-brand-hover'
              : 'border-[var(--nf-color-border-strong)] bg-transparent text-foreground hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
          )}
        >
          {latched ? 'Bypassed · press to restore' : bypassed ? 'Bypassed' : 'Hold to bypass'}
        </button>
        <span className="nf-keycap" aria-hidden="true">
          B
        </span>
      </div>
      <span id="bypass-hint" className="sr-only">
        Hold the button or the B key to hear the original sound. Hold longer than half a second to
        keep it bypassed, then press again to restore. Correction stays on.
      </span>
    </div>
  )
}
