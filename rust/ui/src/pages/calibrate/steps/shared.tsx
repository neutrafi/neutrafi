import { type ReactNode } from 'react'
import { AlertTriangle, Info } from 'lucide-react'
import { type SurveyEngine, type SurveyState } from '@/lib/survey'
import { cn } from '@/lib/utils'

/* ------------------------------------------------------------------ */
/* Shared bits                                                        */
/* ------------------------------------------------------------------ */

export function Panel({
  title,
  right,
  children,
  className,
}: {
  title?: string
  right?: ReactNode
  children: ReactNode
  className?: string
}) {
  return (
    <section className={cn('nf-card p-5', className)}>
      {Boolean(title || right) && (
        <div className="mb-3 flex flex-wrap items-baseline justify-between gap-2">
          {Boolean(title) && <h2 className="text-[14px] font-semibold leading-5">{title}</h2>}
          {Boolean(right) && <span className="nf-meta">{right}</span>}
        </div>
      )}
      {children}
    </section>
  )
}

export function KV({
  label,
  value,
  warn = false,
}: {
  label: string
  value: string
  warn?: boolean
}) {
  return (
    <div className="flex items-baseline justify-between gap-3 border-b border-[var(--nf-color-border-subtle)] py-1.5 last:border-b-0">
      <dt className="text-[11px] text-[var(--nf-color-text-secondary)]">{label}</dt>
      <dd
        className="font-mono text-[11px] tabular-nums"
        style={{
          color: warn ? 'var(--nf-color-feedback-warning)' : 'var(--nf-color-text-primary)',
        }}
      >
        {value}
      </dd>
    </div>
  )
}

export function Hint({ children, warn = false }: { children: ReactNode; warn?: boolean }) {
  return (
    <p
      className="mt-2 flex items-start gap-1.5 text-[11px] leading-4"
      style={{
        color: warn ? 'var(--nf-color-feedback-warning)' : 'var(--nf-color-text-tertiary)',
      }}
    >
      {warn ? (
        <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
      ) : (
        <Info className="mt-0.5 h-3 w-3 shrink-0" aria-hidden="true" />
      )}
      <span>{children}</span>
    </p>
  )
}

export function ProgressBar({
  value,
  label,
  tone = 'measuring',
}: {
  value: number
  label: string
  tone?: 'measuring' | 'live'
}) {
  return (
    <div
      className="nf-meter-track h-2"
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(value)}
      aria-valuetext={`${Math.round(value)} percent`}
    >
      <span
        className="nf-meter-fill"
        data-tone={tone === 'live' ? 'live' : undefined}
        style={{ width: `${value}%` }}
      />
    </div>
  )
}

export function Segmented<T extends string>({
  label,
  value,
  options,
  onChange,
  disabled = false,
}: {
  label: string
  value: T
  options: ReadonlyArray<{ value: T; label: string; disabled?: boolean; hint?: string }>
  onChange: (value: T) => void
  disabled?: boolean
}) {
  return (
    <div className="nf-segmented" role="group" aria-label={label}>
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          aria-pressed={value === option.value}
          disabled={disabled || option.disabled}
          title={option.hint}
          onClick={() => onChange(option.value)}
          className="nf-segment disabled:cursor-not-allowed disabled:opacity-45"
        >
          {option.label}
        </button>
      ))}
    </div>
  )
}

export function FieldLabel({ children, htmlFor }: { children: ReactNode; htmlFor: string }) {
  return (
    <label className="nf-label text-[11px]" htmlFor={htmlFor}>
      {children}
    </label>
  )
}

/** Collapsed by default: long lists live under "Details" (audit F-24). */
export function Details({
  summary,
  children,
  testId,
}: {
  summary: ReactNode
  children: ReactNode
  testId?: string
}) {
  return (
    <details className="nf-tile group mt-3 !rounded-[14px]" data-testid={testId}>
      <summary className="flex cursor-pointer list-none items-center gap-2 rounded-[14px] px-3.5 py-2.5 text-[12px] font-medium text-[var(--nf-color-text-secondary)] hover:text-foreground focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--accent-focus)] [&::-webkit-details-marker]:hidden">
        <span
          aria-hidden="true"
          className="inline-block text-[11px] transition-transform group-open:rotate-90"
        >
          ▸
        </span>
        {summary}
      </summary>
      <div className="px-3.5 pb-3.5">{children}</div>
    </details>
  )
}

export function SeriesLegend({
  items,
}: {
  items: ReadonlyArray<{ label: string; colour: string; dashed?: boolean; band?: boolean }>
}) {
  return (
    <div className="mt-1 flex flex-wrap gap-x-4 gap-y-1 font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
      {items.map((item) => (
        <span key={item.label} className="inline-flex items-center gap-1">
          <span
            className={
              item.band ? 'inline-block h-2.5 w-4 rounded-[2px]' : 'inline-block h-[1.5px] w-3.5'
            }
            style={{
              background: item.dashed
                ? `repeating-linear-gradient(to right, ${item.colour} 0 3px, transparent 3px 5px)`
                : item.colour,
            }}
            aria-hidden="true"
          />
          {item.label}
        </span>
      ))}
    </div>
  )
}

/* ------------------------------------------------------------------ */
/* Step switch                                                        */
/* ------------------------------------------------------------------ */

export interface StepProps {
  state: SurveyState
  engine: SurveyEngine
}

/** What the last accepted sweep warns about. */
export function CaptureWarnings({ warnings }: { warnings: { code: string; message: string }[] }) {
  if (warnings.length === 0) return null
  // The live region wraps the list so the items keep their list semantics.
  return (
    <div role="status">
      <ul
        className="nf-notice mt-3 space-y-1 px-3 py-2"
        data-tone="warning"
        data-testid="capture-warnings"
      >
        {warnings.map((warning) => (
          <li key={warning.code} className="flex items-start gap-1.5 text-[11px] leading-4">
            <AlertTriangle
              className="mt-0.5 h-3 w-3 shrink-0 text-[var(--nf-color-feedback-warning)]"
              aria-hidden="true"
            />
            {warning.message}
          </li>
        ))}
      </ul>
    </div>
  )
}
