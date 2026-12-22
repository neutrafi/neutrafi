import { cn } from '@/lib/utils'

export type StatusTone = 'live' | 'bypassed' | 'measuring' | 'danger' | 'warning'

export interface StatusBadgeProps {
  label: string
  tone?: StatusTone
  className?: string
}

export function StatusBadge({ label, tone = 'live', className }: StatusBadgeProps) {
  return (
    <span
      className={cn('nf-badge', className)}
      data-tone={tone}
      data-testid="status-badge"
      title={label}
    >
      <span className="nf-badge-dot" aria-hidden="true" />
      <span className="truncate leading-4">{label}</span>
    </span>
  )
}
