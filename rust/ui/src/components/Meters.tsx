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
  className,
  compact = false,
}: {
  headroomDb: number | null | undefined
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
      <p className="font-mono text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
        Peak −6.0 dBFS · 2.1 ms · safe
      </p>
    </div>
  )
}

interface StereoMeterProps {
  left?: number
  right?: number
  peakLeft?: number
  peakRight?: number
  className?: string
  height?: number
  disabled?: boolean
}

function meterRole(value: number, label: string) {
  return {
    role: 'meter' as const,
    'aria-label': label,
    'aria-valuemin': -60,
    'aria-valuemax': 0,
    'aria-valuenow': Math.round(value),
    'aria-valuetext': `Peak ${value.toFixed(1)} dBFS`,
  }
}

export function StereoMeter({
  left = -7.6,
  right = -9.2,
  peakLeft = -6,
  peakRight = -8,
  className,
  height = 168,
  disabled = false,
}: StereoMeterProps) {
  const channels = [
    { label: 'Left', short: 'L', value: left, peak: peakLeft },
    { label: 'Right', short: 'R', value: right, peak: peakRight },
  ]
  const toPercent = (db: number) => Math.max(0, Math.min(1, (db + 60) / 60))

  return (
    <div className={cn('flex flex-col gap-1', className)} aria-label="Stereo output meter">
      <span className="nf-eyebrow">OUT</span>
      <div className="flex gap-1.5">
        {channels.map((channel) => (
          <div key={channel.label} className="flex flex-col items-center gap-1">
            <div
              className={cn('nf-meter-track w-3', disabled && 'opacity-50')}
              style={{ height }}
              {...meterRole(channel.value, `${channel.label} output level`)}
            >
              <span
                className="absolute bottom-px left-px right-px rounded-[2px] bg-[var(--accent)]"
                style={{ height: `calc(${toPercent(channel.value) * 100}% - 2px)` }}
              />
              <span
                className="absolute left-0 right-0 h-[1.5px] bg-[var(--nf-color-meter-peak)]"
                style={{ bottom: `calc(${toPercent(channel.peak) * 100}% - 1px)` }}
              />
            </div>
            <span className="font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
              {channel.short}
            </span>
            <span className="font-mono text-[10px] tabular-nums text-[var(--nf-color-text-tertiary)]">
              {channel.value.toFixed(1)}
            </span>
          </div>
        ))}
      </div>
    </div>
  )
}
