import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'

/**
 * Asked before a profile switch drops unsaved Target edits. Save writes the
 * edits into the current profile, Discard drops them, Cancel stays put.
 */
export function ProfileSwitchDialog({
  currentName,
  busy,
  error,
  onSave,
  onDiscard,
  onCancel,
}: {
  currentName: string
  busy: boolean
  error: string | null
  onSave: () => void
  onDiscard: () => void
  onCancel: () => void
}) {
  return (
    <AccessibleDialog
      title="Save target changes?"
      description={`Your unsaved Target edits belong to ${currentName}.`}
      eyebrow="Profiles"
      onClose={onCancel}
      testId="profile-switch-dialog"
      closeLabel="Close dialog"
      widthClass="max-w-[440px]"
      footer={
        <>
          <Button type="button" variant="secondary" onClick={onCancel} disabled={busy}>
            Cancel
          </Button>
          <Button type="button" variant="secondary" onClick={onDiscard} disabled={busy}>
            Discard and switch
          </Button>
          <Button type="button" data-autofocus onClick={onSave} disabled={busy}>
            {busy ? 'Saving…' : 'Save and switch'}
          </Button>
        </>
      }
    >
      {error && (
        <p role="alert" className="nf-note" data-tone="danger">
          {error}
        </p>
      )}
    </AccessibleDialog>
  )
}
