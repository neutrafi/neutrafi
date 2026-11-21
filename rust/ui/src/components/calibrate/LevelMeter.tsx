import { AlertTriangle, Check, CircleAlert, VolumeX } from 'lucide-react'
import type { LevelReading } from '@/lib/survey'
import { cn } from '@/lib/utils'

const TONE = {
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
} as const

function levelPercent(db: number): number {
  return Math.min(100, Math.max(0, ((db + 60) / 60) * 100))
}

export function LevelMeter({
  reading,
  busy = false,
  className,
}: {
  reading: LevelReading
  busy?: boolean
  className?: string
}) {
  const tone = TONE[reading.state]
  const Icon = tone.icon
  const level = levelPercent(reading.levelDb)
  const noise = levelPercent(reading.noiseFloorDb)

  return (
    <div className={cn('flex flex-col gap-3', className)}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="nf-eyebrow">Input level</span>
        <span
          className="inline-flex items-center gap-1.5 rounded-full px-2 py-0.5 font-mono text-[10px] font-semibold"
          style={{ color: tone.color, background: 'var(--nf-color-surface-sunken)' }}
          data-testid="level-state"
        >
          <Icon className="h-3 w-3" aria-hidden="true" />
          {tone.label}
        </span>
      </div>

      <div
        className="nf-meter-track h-5"
        role="meter"
        aria-label="Measurement input level"
        aria-valuemin={-60}
        aria-valuemax={0}
        aria-valuenow={Math.round(reading.levelDb)}
        aria-valuetext={`${reading.levelDb.toFixed(1)} dBFS, ${tone.label}`}
      >
        <span
          className="absolute bottom-px left-px top-px rounded-[2px]"
          style={{
            width: `calc(${level}% - 2px)`,
            background: tone.color,
            opacity: busy ? 0.6 : 0.85,
          }}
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
      <div className="-mt-2 flex justify-between font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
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
        className="flex items-start gap-2 rounded-field border px-3 py-2"
        style={{
          borderColor: reading.state === 'good' ? 'var(--nf-color-border-subtle)' : tone.color,
          background:
            reading.state === 'good'
              ? 'var(--nf-color-surface-sunken)'
              : 'var(--nf-color-feedback-warning-surface)',
        }}
      >
        <Icon
          className="mt-0.5 h-3.5 w-3.5 shrink-0"
          style={{ color: tone.color }}
          aria-hidden="true"
        />
        <p className="text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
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
      <dt className="text-[10px] text-[var(--nf-color-text-secondary)]">{label}</dt>
      <dd className="font-mono text-[10px] tabular-nums" style={{ color }}>
        {value}
      </dd>
    </div>
  )
}
