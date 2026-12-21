import { Button } from '@/components/ui/button'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'

export function VerifyExitDialog({
  onClose,
  onExit,
}: {
  onClose: () => void
  onExit: () => void
}) {
  return (
    <AccessibleDialog
      title="Exit this check?"
      description="The check stops and nothing is saved or changed. The saved filter, recordings and measurement stay as they are."
      onClose={onClose}
      widthClass="max-w-[460px]"
      footer={
        <>
          <Button variant="ghost" size="sm" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="secondary" size="sm" onClick={onExit}>
            Exit check
          </Button>
        </>
      }
    />
  )
}
