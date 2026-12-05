import { useEffect, useRef, useState } from 'react'
import { cn } from '@/lib/utils'

export interface DockMessage {
  text: string
  tone?: 'good' | 'error' | 'muted'
}

const AUTO_DISMISS_MS = 4500

/**
 * Status messages dock into the signal strip instead of floating over content.
 * Each message shows once and auto-dismisses; errors stay until replaced. The
 * live region is always mounted so screen readers announce changes.
 */
export function ToastDock({ message, className }: { message?: DockMessage; className?: string }) {
  const [visibleText, setVisibleText] = useState<string | null>(null)
  const lastShown = useRef<string | null>(null)
  const text = message?.text ?? null
  const tone = message?.tone ?? 'muted'

  useEffect(() => {
    if (!text || text === lastShown.current) return
    lastShown.current = text
    setVisibleText(text)
    if (tone === 'error') return
    const handle = window.setTimeout(() => setVisibleText(null), AUTO_DISMISS_MS)
    return () => window.clearTimeout(handle)
  }, [text, tone])

  return (
    <div
      role="status"
      aria-live="polite"
      data-testid="toast"
      className={cn(
        'min-w-0 truncate font-mono text-[11px] leading-none',
        tone === 'good'
          ? 'text-[var(--nf-color-feedback-live)]'
          : tone === 'error'
            ? 'text-[var(--nf-color-feedback-danger)]'
            : 'text-[var(--nf-color-text-secondary)]',
        className,
      )}
    >
      {visibleText}
    </div>
  )
}
