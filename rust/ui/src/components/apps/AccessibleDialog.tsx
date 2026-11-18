import { X } from 'lucide-react'
import { useEffect, useId, useRef, type ReactNode } from 'react'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'

const FOCUSABLE =
  'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'

interface AccessibleDialogProps {
  title: string
  description?: string
  eyebrow?: string
  onClose: () => void
  children: ReactNode
  footer?: ReactNode
  testId?: string
  widthClass?: string
  closeLabel?: string
}

/**
 * Focus-trapped modal used by the Apps and Outputs sheets. Escape closes it,
 * Tab cycles inside it, focus returns to the invoking control on unmount, and
 * the background scroll is locked while it is open.
 */
export function AccessibleDialog({
  title,
  description,
  eyebrow,
  onClose,
  children,
  footer,
  testId,
  widthClass = 'max-w-[520px]',
  closeLabel = 'Close dialog',
}: AccessibleDialogProps) {
  const titleId = useId()
  const descriptionId = useId()
  const dialogRef = useRef<HTMLDivElement>(null)
  const closeRef = useRef(onClose)
  const previousFocus = useRef<HTMLElement | null>(null)

  useEffect(() => {
    closeRef.current = onClose
  }, [onClose])

  useEffect(() => {
    previousFocus.current = document.activeElement as HTMLElement | null
    const dialog = dialogRef.current
    const preferred = dialog?.querySelector<HTMLElement>('[data-autofocus]')
    const first = dialog?.querySelector<HTMLElement>(FOCUSABLE)
    ;(preferred ?? first)?.focus()

    const previousOverflow = document.body.style.overflow
    document.body.style.overflow = 'hidden'
    return () => {
      document.body.style.overflow = previousOverflow
      previousFocus.current?.focus()
    }
  }, [])

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault()
        closeRef.current()
        return
      }
      if (event.key !== 'Tab') return
      const dialog = dialogRef.current
      if (!dialog) return
      const focusable = dialog.querySelectorAll<HTMLElement>(FOCUSABLE)
      if (focusable.length === 0) {
        event.preventDefault()
        dialog.focus()
        return
      }
      const first = focusable[0]
      const last = focusable[focusable.length - 1]
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault()
        last.focus()
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault()
        first.focus()
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [])

  return (
    <div
      className="fixed inset-0 z-[var(--nf-z-dialog)] flex items-center justify-center p-4"
      data-testid={testId}
    >
      <div
        className="absolute inset-0 bg-[var(--nf-color-surface-scrim)]"
        aria-hidden="true"
        onClick={() => closeRef.current()}
      />
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={description ? descriptionId : undefined}
        tabIndex={-1}
        className={cn(
          'relative z-10 max-h-[calc(100dvh-2rem)] w-full overflow-y-auto rounded-dialog border border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-overlay)] p-5 shadow-dialog',
          widthClass,
        )}
      >
        <div className="flex items-start gap-3">
          <div className="min-w-0 flex-1">
            {eyebrow && <p className="nf-eyebrow">{eyebrow}</p>}
            <h2 id={titleId} className="text-[17px] font-semibold leading-6">
              {title}
            </h2>
            {description && (
              <p
                id={descriptionId}
                className="mt-1 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]"
              >
                {description}
              </p>
            )}
          </div>
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label={closeLabel}
            onClick={() => closeRef.current()}
          >
            <X className="h-4 w-4" aria-hidden="true" />
          </Button>
        </div>

        <div className="mt-4">{children}</div>

        {footer && (
          <div className="mt-5 flex flex-wrap items-center justify-end gap-2 border-t border-[var(--nf-color-border-subtle)] pt-4">
            {footer}
          </div>
        )}
      </div>
    </div>
  )
}
