import { ArrowRight, Unplug } from 'lucide-react'
import { useId, useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Label } from '@/components/ui/label'
import type { AudioDevice, OutputRoute } from '@/lib/outputsApi'

export function DeviceWriteDialog({
  device,
  onClose,
  onConfirm,
}: {
  device: AudioDevice
  onClose: () => void
  onConfirm: () => void
}) {
  const [dontAsk, setDontAsk] = useState(false)
  const checkboxId = useId()
  return (
    <AccessibleDialog
      title={`Change the shared volume for ${device.name}?`}
      description="This is the output’s own level. Every app using it changes, and the level stays after Neutrafi quits."
      eyebrow="Shared device control"
      onClose={onClose}
      testId="device-write-dialog"
      closeLabel="Close shared volume"
      widthClass="max-w-[440px]"
      footer={
        <>
          <Button type="button" variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button type="button" onClick={onConfirm}>
            Change
          </Button>
        </>
      }
    >
      <div className="nf-well flex items-center gap-3 px-3.5 py-3">
        <span className="nf-control flex h-9 w-9 items-center justify-center rounded-full text-[12px] font-semibold tabular-nums">
          68
        </span>
        <div className="min-w-0">
          <p className="text-[14px] font-semibold">{device.name}</p>
          <p className="text-[11.5px] text-[var(--nf-color-text-tertiary)]">
            Hardware volume · shared with every app · persists after quit
          </p>
        </div>
      </div>
      <div className="mt-3 flex items-center gap-2">
        <Checkbox
          id={checkboxId}
          checked={dontAsk}
          onCheckedChange={(value) => setDontAsk(value === true)}
        />
        <Label htmlFor={checkboxId} className="text-[12.5px] font-normal">
          Don’t ask again for this device
        </Label>
      </div>
    </AccessibleDialog>
  )
}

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
      <p className="nf-meta mt-3">
        Last used 2 min ago · profile and Compare pair kept
      </p>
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
