import { Switch } from '@/components/ui/switch'
import { useCorrection } from '@/hooks/useCorrection'
import { cn } from '@/lib/utils'

interface CorrectionControlsProps {
  className?: string
  compact?: boolean
  profileLabel?: string
}

export function CorrectionControls({
  className,
  compact = false,
  profileLabel = 'speaker & room',
}: CorrectionControlsProps) {
  const { enabled, bypassed, setEnabled, beginBypass, endBypass, releaseBypass, latchBypass } =
    useCorrection()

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
          onCheckedChange={setEnabled}
          aria-label="Correction"
          data-testid="correction-switch"
        />
      </div>

      <p
        className={cn(
          'mt-1 font-mono text-[9px] leading-4',
          enabled
            ? 'text-[var(--nf-color-text-tertiary)]'
            : 'text-[var(--nf-color-feedback-warning)]',
        )}
        data-testid="correction-status"
      >
        {!enabled
          ? 'Off · stage disabled'
          : bypassed
            ? 'Bypassed · correction still on'
            : `On · ${profileLabel}`}
      </p>

      <div className="mt-2 flex items-center gap-2">
        <button
          type="button"
          disabled={!enabled}
          aria-pressed={bypassed}
          data-testid="bypass-button"
          onPointerDown={beginBypass}
          onPointerUp={endBypass}
          onPointerLeave={endBypass}
          onPointerCancel={endBypass}
          onClick={(event) => {
            if (event.detail !== 0) return
            if (bypassed) releaseBypass()
            else latchBypass()
          }}
          className={cn(
            'inline-flex min-w-0 items-center justify-center whitespace-nowrap rounded-control border px-3 text-[12px] font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-45',
            compact ? 'h-7 flex-1' : 'h-8',
            bypassed
              ? 'border-transparent bg-primary text-primary-foreground hover:bg-brand-hover'
              : 'border-[var(--nf-color-border-strong)] bg-transparent text-foreground hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
          )}
        >
          {bypassed
            ? compact
              ? 'Bypassed · release'
              : 'Bypassed · click to release'
            : 'Hold to bypass'}
        </button>
        {!compact && (
          <span className="nf-keycap" aria-hidden="true">
            Space
          </span>
        )}
      </div>
    </div>
  )
}
