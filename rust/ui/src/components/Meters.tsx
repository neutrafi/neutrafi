import { cn } from '@/lib/utils'

/** Shown in place of a number when there is no live correction snapshot yet. */
export const HEADROOM_EMPTY = '—'

/**
 * Whole-chain automatic headroom. `headroomDb` is the snapshot value (<= 0): the
 * total attenuation the chain applies. Pass `null` or `undefined` when no
 * snapshot is available; the meter then shows a neutral em dash and no fill.
 */
export function HeadroomMeter({
  headroomDb,
  detail,
  className,
  compact = false,
}: {
  headroomDb: number | null | undefined
  /** Optional factual line under the bar, e.g. the largest applied boost. */
  detail?: string
  className?: string
  compact?: boolean
}) {
  const hasValue = typeof headroomDb === 'number' && Number.isFinite(headroomDb)
  const reduction = hasValue ? Math.max(0, Math.min(24, -headroomDb)) : 0
  const percent = hasValue ? Math.max(4, Math.min(100, (reduction / 12) * 100)) : 0
  // BASE.meter: green into yellow, and on into red once the bar is nearly full.
  const hot = percent > 90
  const valueText = !hasValue
    ? HEADROOM_EMPTY
    : reduction < 0.05
      ? '0.0 dB'
      : `−${reduction.toFixed(1)} dB`
  return (
    <div
      className={cn('flex flex-col', className)}
      title="Automatic level reduction so boosts never clip."
    >
      <div className="flex items-baseline justify-between gap-2">
        <span
          className={cn(
            'font-medium leading-4 text-foreground',
            compact ? 'text-[12px]' : 'text-[13px]',
          )}
        >
          Headroom
        </span>
        <span
          className={cn(
            'font-mono font-semibold leading-4 tabular-nums text-foreground',
            compact ? 'text-[12px]' : 'text-[13px]',
          )}
          data-testid="headroom-value"
        >
          {valueText}
        </span>
      </div>
      <div
        className={cn('nf-meter-track !overflow-visible', compact ? 'mt-1.5 h-1.5' : 'mt-2.5 h-2')}
        role="meter"
        aria-label="Headroom"
        aria-valuemin={0}
        aria-valuemax={24}
        aria-valuenow={hasValue ? Number(reduction.toFixed(1)) : undefined}
        aria-valuetext={hasValue ? `Headroom ${valueText}` : 'Headroom unavailable'}
      >
        {hasValue && (
          <span
            className="nf-headroom-fill"
            data-hot={hot || undefined}
            style={{ width: `${percent}%` }}
          />
        )}
      </div>
      {detail && (
        <p
          className={cn(
            'font-mono leading-4 text-[var(--nf-color-text-tertiary)]',
            compact ? 'mt-0.5 text-[10px]' : 'mt-1 text-[11px]',
          )}
        >
          {detail}
        </p>
      )}
    </div>
  )
}
