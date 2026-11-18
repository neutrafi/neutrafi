import type { ReactNode } from 'react'
import { cn } from '@/lib/utils'

interface EmptyStateProps {
  title: string
  body: string
  designRef?: string
  icon?: ReactNode
  action?: ReactNode
  className?: string
}

export function EmptyState({ title, body, designRef, icon, action, className }: EmptyStateProps) {
  return (
    <div
      className={cn(
        'flex min-h-[200px] flex-col items-start justify-center gap-3 rounded-panel border border-dashed border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-raised)] p-6',
        className,
      )}
    >
      <span
        className="flex h-10 w-10 items-center justify-center rounded-full bg-[var(--nf-empty-icon-bg)] text-[var(--nf-color-text-secondary)]"
        aria-hidden="true"
      >
        {icon ?? (
          <svg viewBox="0 0 24 24" width="20" height="20" fill="none" aria-hidden="true">
            <path
              d="M4 17V7m4 10V9m4 8V5m4 12v-6m4 6V8"
              stroke="currentColor"
              strokeWidth="1.5"
              strokeLinecap="round"
            />
          </svg>
        )}
      </span>
      <div>
        <h2 className="text-[16px] font-semibold leading-6">{title}</h2>
        <p className="mt-1 max-w-[52ch] text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
          {body}
        </p>
        {designRef && (
          <p className="mt-2 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            {designRef}
          </p>
        )}
      </div>
      {action}
    </div>
  )
}
