import { Button } from '@/components/ui/button'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'

/** Asks what happens to the measured spots. The demo has none, so it only leaves. */
export function SurveyExitDialog({
  demo,
  onClose,
  onExit,
}: {
  demo: boolean
  onClose: () => void
  onExit: (keepDraft: boolean) => void
}) {
  return (
    <AccessibleDialog
      title={demo ? 'Exit the demo?' : 'Exit this measurement?'}
      description={
        demo
          ? 'The demo keeps no draft. A draft of your own measurement stays as it is.'
          : 'The test sound stops and your music plays again. You can keep the draft and continue later, or discard the spots measured so far.'
      }
      onClose={onClose}
      widthClass="max-w-[460px]"
      footer={
        <>
          <Button variant="ghost" size="sm" onClick={onClose}>
            Cancel
          </Button>
          {demo ? (
            <Button variant="secondary" size="sm" onClick={() => onExit(false)}>
              Exit demo
            </Button>
          ) : (
            <>
              <Button variant="secondary" size="sm" onClick={() => onExit(true)}>
                Keep draft and exit
              </Button>
              <Button variant="destructive" size="sm" onClick={() => onExit(false)}>
                Discard and exit
              </Button>
            </>
          )}
        </>
      }
    />
  )
}
