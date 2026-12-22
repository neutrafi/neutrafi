import { StatusBadge } from '@/components/StatusBadge'
import { BitPerfectToggle } from '@/components/outputs/BitPerfectToggle'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import type { AudioDevice, OutputsState } from '@/lib/outputsApi'
import type { Platform } from '@/lib/platform'
import { cn } from '@/lib/utils'
import { FormatControls } from './FormatControls'
import { pathStatus, correctionOn, signalSteps } from './signalPath'
import { useOutputFormat } from './useOutputFormat'
import { useBitPerfectSetting, useCorrectionStatus, useVolumeStatus } from './useSignalInputs'

/**
 * The output in use, from the app to the device: what each step does to the
 * sound, then the format controls. Shown at the top of the Outputs page.
 */
export function SignalPathCard({
  device,
  platform,
  surveyActive,
  onState,
  onNotice,
}: {
  device: AudioDevice
  platform: Platform
  surveyActive: boolean
  onState: (state: OutputsState) => void
  onNotice: (message: string) => void
}) {
  const model = useOutputFormat(device.id, device.sampleRate)
  const correction = useCorrectionStatus()
  const volume = useVolumeStatus()
  const { audio: status } = useSystemAudio()
  const audio = { running: status.running, faulted: status.correctionFaulted === true }
  const steps = signalSteps({ audio, device, format: model.format, correction, volume })
  const corrected = correctionOn(correction)
  const bitPerfect = useBitPerfectSetting()
  // The same rule as the desktop's step-aside: macOS and Linux, setting on, Correction off.
  const steppedAside = corrected === false && bitPerfect && platform !== 'win'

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
          label={pathStatus(correction, audio, steppedAside)}
          tone={corrected ? 'warning' : steppedAside ? 'live' : 'bypassed'}
        />
      </div>

      <ol aria-label="Signal path" className="mt-3 grid gap-2 sm:grid-cols-5">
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
