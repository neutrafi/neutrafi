import { useEffect, useState } from 'react'
import { X } from 'lucide-react'
import { cn } from '@/lib/utils'

export interface DockMessage {
  text: string
  tone?: 'good' | 'error' | 'muted'
}

const AUTO_DISMISS_MS = 4500

/**
 * Status messages dock into the signal strip instead of floating over content.
 * Each message object shows once and auto-dismisses; errors stay until replaced
 * or dismissed. A repeated text shows again when it arrives as a new message.
 * The live region is always mounted so screen readers announce changes.
 */
export function ToastDock({ message, className }: { message?: DockMessage; className?: string }) {
  const [visible, setVisible] = useState<DockMessage | null>(null)
  const [seen, setSeen] = useState<DockMessage | undefined>(undefined)

  // A new message object (even with the same text) replaces what is shown.
  if (message !== seen) {
    setSeen(message)
    if (message) setVisible(message)
  }

  useEffect(() => {
    if (!visible || visible.tone === 'error') return
    const handle = window.setTimeout(() => setVisible(null), AUTO_DISMISS_MS)
    return () => window.clearTimeout(handle)
  }, [visible])

  const tone = visible?.tone ?? 'muted'

  return (
    <div
      role="status"
      aria-live="polite"
      data-testid="toast"
      className={cn(
        'flex min-w-0 items-start gap-2 font-mono text-[11px] leading-[13px]',
        tone === 'good'
          ? 'text-[var(--nf-color-feedback-live)]'
          : tone === 'error'
            ? 'text-[var(--nf-color-feedback-danger)]'
            : 'text-[var(--nf-color-text-secondary)]',
        className,
      )}
    >
      <span className="line-clamp-2 min-w-0">{visible?.text}</span>
      {visible && tone === 'error' && (
        <button
          type="button"
          aria-label="Dismiss message"
          onClick={() => setVisible(null)}
          className="mt-px shrink-0 rounded-sm p-px hover:text-foreground"
        >
          <X className="h-3 w-3" aria-hidden="true" />
        </button>
      )}
    </div>
  )
}
