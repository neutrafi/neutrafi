import { ArrowRight, Unplug } from 'lucide-react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import type { AudioDevice, OutputRoute } from '@/lib/outputsApi'

export function DeviceLostDialog({
  device,
  fallback,
  onChooseAnother,
  onRetry,
  onKeepPlaying,
}: {
  device: AudioDevice
  fallback: AudioDevice | null
  onChooseAnother: () => void
  onRetry: () => void
  onKeepPlaying: () => void
}) {
  return (
    <AccessibleDialog
      title={`${device.name} disconnected`}
      description={`Playback moved to ${fallback?.name ?? 'the system default'}. Your profile is still saved.`}
      eyebrow="Output lost"
      onClose={onKeepPlaying}
      testId="device-lost-dialog"
      closeLabel="Close output lost"
      widthClass="max-w-[460px]"
      footer={
        <>
          <Button type="button" variant="ghost" onClick={onChooseAnother}>
            Choose another output
          </Button>
          <Button type="button" variant="secondary" onClick={onRetry}>
            Retry connection
          </Button>
          <Button type="button" onClick={onKeepPlaying}>
            Keep playing
          </Button>
        </>
      }
    >
      <div className="nf-note" data-tone="warning">
        <Unplug aria-hidden="true" />
        <p>
          Routes that referenced {device.name} are marked unavailable. Neutrafi never guesses
          channel numbers; rebind a route when the device returns.
        </p>
      </div>
      <p className="nf-meta mt-3">Last used 2 min ago · profile and Compare pair kept</p>
    </AccessibleDialog>
  )
}

export function RebindDialog({
  route,
  device,
  suggestion,
  onUseSuggestion,
  onApplyWithoutOutput,
  onClose,
}: {
  route: OutputRoute
  device: AudioDevice | null
  suggestion: AudioDevice | null
  onUseSuggestion: () => void
  onApplyWithoutOutput: () => void
  onClose: () => void
}) {
  return (
    <AccessibleDialog
      title="This route was made for a different output"
      description={`“${route.name}” used ${device?.name ?? 'a disconnected device'} · outputs ${route.leftChannel}–${route.rightChannel}. That device isn’t connected.`}
      eyebrow="Rebind route"
      onClose={onClose}
      testId="rebind-dialog"
      closeLabel="Close rebind route"
      widthClass="max-w-[520px]"
      footer={
        <>
          <Button type="button" variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button type="button" variant="secondary" onClick={onApplyWithoutOutput}>
            Apply without output
          </Button>
        </>
      }
    >
      {suggestion ? (
        <div className="nf-well p-3.5">
          <p className="nf-group-label">Suggested</p>
          <div className="mt-1.5 flex flex-wrap items-center gap-2">
            <span className="text-[13px] font-semibold">
              {suggestion.name} · outputs {route.leftChannel}–{route.rightChannel}
            </span>
            <Button type="button" size="sm" className="ml-auto" onClick={onUseSuggestion}>
              Use for this profile
              <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
          </div>
          <p className="nf-meta mt-1.5">
            Never guesses channel numbers when the channel count differs.
          </p>
        </div>
      ) : (
        <p className="nf-well px-4 py-5 text-center text-[12.5px] text-[var(--nf-color-text-secondary)]">
          No suggestion. Connect the original device, then rescan.
        </p>
      )}
    </AccessibleDialog>
  )
}
