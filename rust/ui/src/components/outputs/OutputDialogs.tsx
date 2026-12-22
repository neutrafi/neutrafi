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
      description={`Playback moved to ${fallback?.name ?? 'the system default'}. The sound of ${device.name} is kept.`}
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
      <p className="nf-meta mt-3">The Compare pair is kept.</p>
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
  suggestion: { device: AudioDevice; channels: readonly [number, number] } | null
  onUseSuggestion: () => void
  onApplyWithoutOutput: () => void
  onClose: () => void
}) {
  const channelsNow = device?.connected ? device.channels : null
  const reason =
    channelsNow === null
      ? 'That device isn’t connected.'
      : `That device has ${channelsNow} ${channelsNow === 1 ? 'output' : 'outputs'} now.`
  return (
    <AccessibleDialog
      title={
        channelsNow === null
          ? 'This route was made for a different output'
          : 'The device lacks the outputs of this route'
      }
      description={`“${route.name}” used ${device?.name ?? 'a disconnected device'} · outputs ${route.leftChannel}–${route.rightChannel}. ${reason}`}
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
              {suggestion.device.name} · outputs {suggestion.channels.join('–')}
            </span>
            <Button type="button" size="sm" className="ml-auto" onClick={onUseSuggestion}>
              Use this output
              <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
          </div>
          <p className="nf-meta mt-1.5">The route keeps its mode, trim and balance.</p>
        </div>
      ) : (
        <p className="nf-well px-4 py-5 text-center text-[12.5px] text-[var(--nf-color-text-secondary)]">
          No suggestion. Connect {channelsNow === null ? 'the original device' : 'another output'},
          then rescan.
        </p>
      )}
    </AccessibleDialog>
  )
}
