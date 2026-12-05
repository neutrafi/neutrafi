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
      className={cn('nf-note', className)}
      data-tone={tone === 'warning' ? 'warning' : undefined}
    >
      <Icon aria-hidden="true" />
      <div className="min-w-0">
        {title && <p className="nf-note-title">{title}</p>}
        <p className={cn(title && 'mt-0.5')}>{children}</p>
      </div>
    </div>
  )
}
