import { X } from 'lucide-react'
import { useId, useRef, type ReactNode } from 'react'
import { Button } from '@/components/ui/button'
import { useModalFocus } from '@/hooks/useModalFocus'
import { isTauri } from '@/lib/api'
import { cn } from '@/lib/utils'
import { isPopoverRoute } from '@/popover/trayApi'

interface AccessibleDialogProps {
  title: string
  description?: ReactNode
  eyebrow?: string
  onClose: () => void
  children?: ReactNode
  footer?: ReactNode
  testId?: string
  widthClass?: string
  closeLabel?: string
  /** Whether a click beside the dialog closes it. */
  closeOnOutsideClick?: boolean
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
  closeOnOutsideClick = true,
}: AccessibleDialogProps) {
  const titleId = useId()
  const descriptionId = useId()
  const dialogRef = useRef<HTMLDivElement>(null)
  useModalFocus(dialogRef, onClose)

  return (
    <div
      className={cn(
        // No margin: a parent's space-y would push the scrim off the top edge.
        'fixed inset-0 z-[var(--nf-z-dialog)] !m-0 flex items-center justify-center p-4',
        // The tray window is transparent outside its rounded panel, so the scrim keeps to it.
        isPopoverRoute() && isTauri && 'overflow-hidden rounded-popover',
      )}
      data-testid={testId}
    >
      <div
        className="absolute inset-0 bg-[var(--nf-color-surface-scrim)]"
        aria-hidden="true"
        onClick={closeOnOutsideClick ? () => onClose() : undefined}
      />
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={description ? descriptionId : undefined}
        tabIndex={-1}
        className={cn(
          'nf-dialog relative z-10 max-h-[calc(100dvh-2rem)] w-full overflow-y-auto p-6 animate-nf-rise-in',
          widthClass,
        )}
      >
        <div className="flex items-start gap-3">
          <div className="min-w-0 flex-1">
            {eyebrow && <p className="nf-eyebrow">{eyebrow}</p>}
            <h2 id={titleId} className="text-[17px] font-semibold leading-6">
              {title}
            </h2>
            {Boolean(description) && (
              <p
                id={descriptionId}
                className="mt-1 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]"
              >
                {description}
              </p>
            )}
          </div>
          <Button
            type="button"
            variant="secondary"
            size="icon-sm"
            className="nf-control rounded-full"
            aria-label={closeLabel}
            onClick={() => onClose()}
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        </div>

        <div className="mt-4">{children}</div>

        {Boolean(footer) && (
          <div className="mt-5 flex flex-wrap items-center justify-end gap-2 border-t border-[var(--nf-color-border-subtle)] pt-4">
            {footer}
          </div>
        )}
      </div>
    </div>
  )
}
