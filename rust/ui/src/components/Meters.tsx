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
  const valueText = !hasValue
    ? HEADROOM_EMPTY
    : reduction < 0.05
      ? '0.0 dB'
      : `−${reduction.toFixed(1)} dB`
  return (
    <div
      className={cn('flex flex-col gap-1', className)}
      title="Automatic level reduction so boosts never clip."
    >
      <div className="flex items-baseline justify-between gap-2">
        <span
          className={cn(
            'font-medium text-[var(--nf-color-text-secondary)]',
            compact ? 'text-[10px]' : 'text-[11px]',
          )}
        >
          Headroom
        </span>
        <span
          className="font-mono text-[10px] tabular-nums text-foreground"
          data-testid="headroom-value"
        >
          {valueText}
        </span>
      </div>
      <div
        className="nf-meter-track h-1.5"
        role="meter"
        aria-label="Headroom"
        aria-valuemin={0}
        aria-valuemax={24}
        aria-valuenow={hasValue ? Number(reduction.toFixed(1)) : undefined}
        aria-valuetext={hasValue ? `Headroom ${valueText}` : 'Headroom unavailable'}
      >
        {hasValue && (
          <span
            className="absolute bottom-px left-px top-px rounded-[2px] bg-[var(--nf-color-meter-headroom)]"
            style={{ width: `calc(${percent}% - 2px)` }}
          />
        )}
      </div>
      {detail && (
        <p className="font-mono text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
          {detail}
        </p>
      )}
    </div>
  )
}
