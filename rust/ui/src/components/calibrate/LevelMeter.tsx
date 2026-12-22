import { AlertTriangle, Check, CircleAlert, VolumeX } from 'lucide-react'
import type { LevelReading } from '@/lib/survey'
import { cn } from '@/lib/utils'

export const LEVEL_TONE = {
  'too-quiet': {
    icon: VolumeX,
    color: 'var(--nf-color-feedback-warning)',
    label: 'Too quiet',
  },
  good: { icon: Check, color: 'var(--nf-color-feedback-live)', label: 'Good' },
  clipping: {
    icon: CircleAlert,
    color: 'var(--nf-color-feedback-danger)',
    label: 'Clipping',
  },
  noisy: {
    icon: AlertTriangle,
    color: 'var(--nf-color-feedback-warning)',
    label: 'Too noisy',
  },
  processed: {
    icon: AlertTriangle,
    color: 'var(--nf-color-feedback-warning)',
    label: 'Changes the sound',
  },
} as const

function levelPercent(db: number): number {
  return Math.min(100, Math.max(0, ((db + 60) / 60) * 100))
}

export function LevelMeter({
  reading,
  busy = false,
  className,
}: {
  reading: LevelReading | null
  busy?: boolean
  className?: string
}) {
  if (reading === null) {
    return (
      <div className={cn('flex flex-col gap-3', className)}>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="nf-eyebrow">Input level</span>
          <span className="nf-badge !text-[11px]" data-testid="level-state">
            Not checked yet
          </span>
        </div>
        <div
          className="nf-meter-track h-2.5"
          role="meter"
          aria-label="Measurement input level"
          aria-valuemin={-60}
          aria-valuemax={0}
          aria-valuetext="Not checked yet"
        />
        <p className="text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Run the level check to see the input level.
        </p>
      </div>
    )
  }
  const tone = LEVEL_TONE[reading.state]
  const Icon = tone.icon
  const level = levelPercent(reading.levelDb)
  const noise = levelPercent(reading.noiseFloorDb)

  return (
    <div className={cn('flex flex-col gap-3', className)}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="nf-eyebrow">Input level</span>
        <span
          className="nf-badge !text-[11px]"
          style={{ ['--nf-badge-tone' as string]: tone.color }}
          data-testid="level-state"
        >
          <Icon className="h-3 w-3" style={{ color: tone.color }} aria-hidden="true" />
          {tone.label}
        </span>
      </div>

      <div
        className="nf-meter-track h-2.5"
        role="meter"
        aria-label="Measurement input level"
        aria-valuemin={-60}
        aria-valuemax={0}
        aria-valuenow={Math.round(reading.levelDb)}
        aria-valuetext={`${reading.levelDb.toFixed(1)} dBFS, ${tone.label}`}
      >
        <span
          className="nf-meter-fill"
          data-tone={
            reading.state === 'good' ? 'live' : reading.state === 'clipping' ? 'danger' : 'warning'
          }
          style={{ width: `${level}%`, opacity: busy ? 0.6 : 1 }}
        />
        <span
          className="absolute inset-y-0 w-px bg-[var(--nf-color-text-primary)]"
          style={{ left: `${noise}%` }}
          aria-hidden="true"
        />
        <span
          className="absolute inset-y-0 w-px bg-[var(--accent)]"
          style={{ left: `${levelPercent(-20)}%` }}
          aria-hidden="true"
        />
      </div>
      <div className="-mt-2 flex justify-between font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
        <span>−60</span>
        <span>noise floor</span>
        <span>target −20</span>
        <span>0 dBFS</span>
      </div>

      <dl className="grid grid-cols-2 gap-x-6 gap-y-1.5 sm:grid-cols-4">
        <Row label="Peak" value={`${reading.levelDb.toFixed(1)} dBFS`} />
        <Row label="Noise floor" value={`${reading.noiseFloorDb.toFixed(0)} dBFS`} />
        <Row
          label="Signal vs noise"
          value={`${reading.snrDb.toFixed(0)} dB`}
          state={reading.snrDb >= 20 ? 'pass' : 'warn'}
        />
        <Row
          label="Clipping"
          value={reading.clipping}
          state={reading.clipping === 'none' ? 'pass' : 'fail'}
        />
        <Row
          label="Drift"
          value={`${reading.driftMs.toFixed(1)} ms`}
          state={reading.driftMs < 1 ? 'pass' : 'warn'}
        />
      </dl>

      <div
        className="nf-notice flex items-start gap-2 px-3.5 py-2.5"
        style={reading.state === 'good' ? undefined : { ['--nf-tone' as string]: tone.color }}
      >
        <Icon
          className="mt-0.5 h-3.5 w-3.5 shrink-0"
          style={{ color: tone.color }}
          aria-hidden="true"
        />
        <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
          <span className="font-medium text-[var(--nf-color-text-primary)]">{reading.title}</span>{' '}
          {reading.fix}
        </p>
      </div>
    </div>
  )
}

function Row({
  label,
  value,
  state = 'pass',
}: {
  label: string
  value: string
  state?: 'pass' | 'warn' | 'fail'
}) {
  const color =
    state === 'pass'
      ? 'var(--nf-color-feedback-live)'
      : state === 'warn'
        ? 'var(--nf-color-feedback-warning)'
        : 'var(--nf-color-feedback-danger)'
  return (
    <div className="flex items-baseline justify-between gap-2 border-b border-[var(--nf-color-border-subtle)] pb-1">
      <dt className="text-[11px] text-[var(--nf-color-text-secondary)]">{label}</dt>
      <dd className="font-mono text-[11px] tabular-nums" style={{ color }}>
        {value}
      </dd>
    </div>
  )
}
