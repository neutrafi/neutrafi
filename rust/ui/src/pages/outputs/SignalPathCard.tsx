import { StatusBadge } from '@/components/StatusBadge'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import { BitPerfectToggle } from '@/components/outputs/BitPerfectToggle'
import {
  isPlainRoute,
  type AudioDevice,
  type OutputRoute,
  type OutputsState,
} from '@/lib/outputsApi'
import type { Platform } from '@/lib/platform'
import { switchStatus } from '@/lib/switchStatus'
import { cn } from '@/lib/utils'
import { FormatControls } from './FormatControls'
import { signalSteps } from './signalPath'
import { useOutputFormat } from './useOutputFormat'
import { useBitPerfectSetting, useCorrectionStatus, useVolumeStatus } from './useSignalInputs'

/**
 * The output in use, from the app to the device: what each step does to the
 * sound, then the format controls. Shown at the top of the Outputs page.
 */
export function SignalPathCard({
  device,
  route,
  platform,
  surveyActive,
  onState,
  onNotice,
}: {
  device: AudioDevice
  /** The route in use on this device. */
  route: OutputRoute | null
  platform: Platform
  surveyActive: boolean
  onState: (state: OutputsState) => void
  onNotice: (message: string) => void
}) {
  const model = useOutputFormat(device.id, device.sampleRate)
  const correction = useCorrectionStatus()
  const volume = useVolumeStatus()
  const { audio } = useSystemAudio()
  const running = audio.running
  const faulted = audio.correctionFaulted === true
  const steps = signalSteps({
    device,
    format: model.format,
    correction,
    running,
    faulted,
    volume,
    route,
  })
  const bitPerfect = useBitPerfectSetting()
  // The same rule as the desktop's step-aside: macOS and Linux, setting on, Neutrafi off,
  // a route that changes nothing, and no volume or mute that only Neutrafi can apply.
  const wantsAside = correction?.settings.enabled === false && bitPerfect && platform !== 'win'
  const volumeLowers =
    volume !== null &&
    ((volume.path === 'software' && volume.level < 1) ||
      (volume.muted && !device.capabilities?.mute))
  const keptBy = !wantsAside
    ? null
    : route && !isPlainRoute(route)
      ? `${route.name} changes the channels or the level, so Neutrafi stays in the audio path.`
      : volumeLowers
        ? 'Only Neutrafi can turn down or mute this output, so it stays in the audio path until the volume is at 100% and not muted.'
        : null
  const steppedAside = wantsAside && !keptBy
  const status = correction
    ? switchStatus({
        enabled: correction.settings.enabled,
        bypassed: correction.bypassed,
        running,
        plays: correction.plays,
        faulted,
        measuring: audio.measuring,
        steppedAside,
      }).label
    : 'Status unknown'
  const changed = steps.some((step) => step.id === 'neutrafi' && step.changesSamples)

  return (
    <section
      className="nf-card mb-5 p-5"
      aria-labelledby="signal-path-title"
      data-testid="signal-path-card"
    >
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <h2 id="signal-path-title" className="text-[15px] font-semibold">
            {device.name}
          </h2>
          <p className="nf-meta mt-0.5">In use</p>
        </div>
        <StatusBadge
          label={status}
          // Here green means untouched samples, as on the steps below.
          tone={changed ? 'warning' : steppedAside ? 'live' : 'bypassed'}
        />
      </div>

      <ol
        aria-label="Signal path"
        className={cn('mt-3 grid gap-2', steps.length > 5 ? 'sm:grid-cols-3' : 'sm:grid-cols-5')}
      >
        {steps.map((step) => (
          <li
            key={step.id}
            data-step={step.id}
            data-changes={step.changesSamples ? 'true' : 'false'}
            className={cn(
              'rounded-[14px] border px-3 py-2.5',
              step.changesSamples
                ? 'border-[var(--nf-color-feedback-warning)]'
                : 'border-[var(--nf-ink-line)]',
            )}
          >
            <p className="nf-meta">{step.label}</p>
            <p className="mt-0.5 text-[13px] font-semibold tabular-nums">{step.value}</p>
            <p className="nf-meta mt-0.5 leading-4">{step.line}</p>
          </li>
        ))}
      </ol>
      <p className="nf-meta mt-3">Steps with a warning edge change the samples.</p>

      <div data-testid="signal-path-bit-perfect-slot" className="mt-3">
        <BitPerfectToggle />
        {keptBy && <p className="nf-meta">{keptBy}</p>}
      </div>

      <div className="mt-4 border-t border-[var(--nf-ink-line)] pt-4">
        <FormatControls
          device={device}
          platform={platform}
          surveyActive={surveyActive}
          model={model}
          onState={onState}
          onNotice={onNotice}
        />
      </div>
    </section>
  )
}
