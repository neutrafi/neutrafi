import { AlertTriangle, Info } from 'lucide-react'
import type { ReactNode } from 'react'
import { cn } from '@/lib/utils'

export function PlatformNote({
  title,
  children,
  tone = 'info',
  className,
}: {
  title?: string
  children: ReactNode
  tone?: 'info' | 'warning'
  className?: string
}) {
  const Icon = tone === 'warning' ? AlertTriangle : Info
  return (
    <div
      role="note"
      className={cn(
        'flex items-start gap-2 rounded-field border px-3 py-2 text-[10px] leading-4',
        tone === 'warning'
          ? 'border-[var(--nf-color-border-default)] bg-[var(--nf-color-feedback-warning-surface)] text-[var(--nf-color-feedback-warning)]'
          : 'border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-surface-sunken)] text-[var(--nf-color-text-secondary)]',
        className,
      )}
    >
      <Icon className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
      <div className="min-w-0">
        {title && <p className="font-semibold">{title}</p>}
        <p className={cn(title && 'mt-0.5')}>{children}</p>
      </div>
    </div>
  )
}
