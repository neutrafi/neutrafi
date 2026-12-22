import type { ReactNode } from 'react'
import * as diag from '@/lib/diagnosticsApi'
import type { CheckStatus } from '@/lib/diagnosticsApi'
import type { CheckId, Result } from './hardwareCheckModel'
import { STATUS_LABEL, STATUS_TONE } from './hardwareCheckModel'

function StatusBadge({ status, unavailable }: { status: CheckStatus; unavailable?: boolean }) {
  // A check that needs another platform says so instead of "Not run".
  const label = unavailable ? 'Not available' : STATUS_LABEL[status]
  return (
    <span
      data-testid="check-status"
      data-status={unavailable ? 'unavailable' : status}
      data-tone={unavailable ? 'neutral' : STATUS_TONE[status]}
      className="nf-badge !text-[11px]"
    >
      <span className="nf-badge-dot" aria-hidden="true" />
      {label}
    </span>
  )
}

export function CheckCard({
  id,
  title,
  hint,
  result,
  children,
  action,
  unavailable = false,
}: {
  id: CheckId
  title: string
  hint: string
  result: Result | undefined
  children?: ReactNode
  action?: ReactNode
  /** The check needs a platform backend this system does not have. */
  unavailable?: boolean
}) {
  const status = result?.status ?? 'notRun'
  return (
    <section
      className="nf-card p-5"
      aria-labelledby={`check-${id}-title`}
      data-testid={`check-${id}`}
    >
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 flex-1">
          <h3 id={`check-${id}-title`} className="text-[14px] font-semibold">
            {title}
          </h3>
          <p className="mt-0.5 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
            {hint}
          </p>
        </div>
        <div className="flex items-center gap-3">
          <StatusBadge status={status} unavailable={unavailable && !result} />
          {action}
        </div>
      </div>
      {children}
      {result && (
        <>
          <p className="mt-3 text-[12px] leading-5" data-testid={`check-${id}-summary`}>
            {result.summary}
          </p>
          {result.answer && (
            <p className="mt-1 text-[11px] text-[var(--nf-color-text-secondary)]">
              You said: {result.answer}
            </p>
          )}
          <details className="mt-2">
            <summary className="cursor-pointer text-[11px] text-[var(--nf-color-text-secondary)]">
              Raw details
            </summary>
            <pre className="nf-well mt-2 max-h-64 overflow-auto p-3 font-mono text-[11px] leading-4">
              {JSON.stringify(result.details, null, 2)}
            </pre>
          </details>
        </>
      )}
    </section>
  )
}

export function LevelSlider({
  value,
  onChange,
  disabled,
}: {
  value: number
  onChange: (next: number) => void
  disabled?: boolean
}) {
  return (
    <label className="flex items-center gap-2 text-[11px] text-[var(--nf-color-text-secondary)]">
      <span className="whitespace-nowrap">Check level {value} dBFS</span>
      <input
        type="range"
        aria-label="Check level"
        min={diag.CHECK_LEVEL_MIN_DBFS}
        max={diag.CHECK_LEVEL_MAX_DBFS}
        step={1}
        value={value}
        disabled={disabled}
        onChange={(event) => onChange(Number(event.target.value))}
        className="nf-range w-40"
        style={{
          ['--range-progress' as string]: `${((value - diag.CHECK_LEVEL_MIN_DBFS) / (diag.CHECK_LEVEL_MAX_DBFS - diag.CHECK_LEVEL_MIN_DBFS)) * 100}%`,
        }}
      />
      <span className="whitespace-nowrap font-mono text-[11px]">
        max {diag.CHECK_LEVEL_MAX_DBFS} dBFS
      </span>
    </label>
  )
}

export function SelectField({
  label,
  value,
  options,
  empty = 'None found',
  onChange,
}: {
  label: string
  value: string
  options: Array<{ value: string; label: string }>
  /** Shown while there is nothing to choose. */
  empty?: string
  onChange: (value: string) => void
}) {
  return (
    <label className="flex flex-col gap-1 text-[11px] text-[var(--nf-color-text-secondary)]">
      {label}
      <select
        aria-label={label}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        className="nf-select h-8"
      >
        {options.length === 0 && <option value="">{empty}</option>}
        {options.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </select>
    </label>
  )
}
