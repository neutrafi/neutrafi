import { ChevronRight } from 'lucide-react'
import { useState, type ReactNode } from 'react'
import {
  FormatChangeDialog,
  rateOptions,
  type FormatChangeKind,
} from '@/components/outputs/FormatChangeDialog'
import { Button } from '@/components/ui/button'
import { hostOpenSystemSettings } from '@/lib/hostApi'
import {
  changeSampleRate,
  setBitDepth,
  setBufferFrames,
  SYSTEM_DEFAULT,
  type AudioDevice,
  type OutputsState,
} from '@/lib/outputsApi'
import {
  formatReadOnlyNote,
  sampleRateNote,
  supportsSampleRateChange,
  type Platform,
} from '@/lib/platform'
import {
  bufferChoices,
  bufferMs,
  channelLabel,
  depthChoices,
  disabledNote,
  kHz,
  rateChoices,
  withSystemDefault,
  type Choice,
} from './formatModel'
import { useOutputFormat, type OutputFormatModel } from './useOutputFormat'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

function ChoiceGroup({
  label,
  choices,
  selected,
  onPick,
}: {
  label: string
  choices: Choice[]
  selected: number | null
  onPick: (value: number) => void
}) {
  const note = disabledNote(choices)
  return (
    <>
      <div role="group" aria-label={label} className="nf-segmented flex flex-wrap">
        {choices.map((choice) => (
          <button
            key={choice.value}
            type="button"
            className="nf-segment px-2.5 tabular-nums disabled:opacity-45"
            aria-pressed={selected === choice.value}
            aria-label={`${label} ${choice.label}`}
            disabled={choice.disabledReason !== null}
            title={choice.disabledReason ?? undefined}
            onClick={() => onPick(choice.value)}
          >
            {choice.label}
          </button>
        ))}
      </div>
      {note && <p className="nf-meta mt-1.5 leading-4">{note}</p>}
    </>
  )
}

function Field({ label, meta, children }: { label: string; meta?: string; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <div className="mb-1.5 flex items-baseline justify-between gap-2">
        <span className="text-[12.5px] font-semibold">{label}</span>
        {meta && <span className="nf-meta tabular-nums">{meta}</span>}
      </div>
      {children}
    </div>
  )
}

/**
 * The format controls of one output: sample rate, buffer size, bit depth and
 * channels. Used in the signal path card and in each other device's Format
 * disclosure. A control the platform or device does not allow is shown read
 * only, with the reason.
 */
export function FormatControls({
  device,
  platform,
  surveyActive,
  model,
  onState,
  onNotice,
}: {
  device: AudioDevice
  platform: Platform
  surveyActive: boolean
  model: OutputFormatModel
  onState: (state: OutputsState) => void
  onNotice: (message: string) => void
}) {
  const [dialog, setDialog] = useState<{ kind: FormatChangeKind; value: number } | null>(null)
  const { format, error } = model
  const linux = platform === 'linux'
  const rates = rateChoices(device, surveyActive)
  const currentRate = Math.round(device.sampleRate)

  if (!format) {
    return (
      <p role="status" className="nf-meta">
        {error ?? 'Loading the format…'}
      </p>
    )
  }

  // Linux writes the sound server's settings, so each control also offers Default:
  // it removes Neutrafi's setting for that value.
  const withDefault = (choices: Choice[]) =>
    linux ? withSystemDefault(choices, surveyActive) : choices
  const rateEditable =
    supportsSampleRateChange(platform) &&
    device.capabilities?.sampleRate !== false &&
    format.readOnlyReason === null
  const rateList = withDefault(rates)
  const bufferWritable = format.bufferWritable
  const depthWritable = format.bitDepthWritable
  const buffers = withDefault(bufferChoices(format, surveyActive))
  const depths = withDefault(depthChoices(format, surveyActive))
  const unknown = linux ? 'Default' : 'Unknown'
  const bufferLabel = format.bufferFrames === null ? unknown : `${format.bufferFrames} frames`
  const enabled = (choices: Choice[]) =>
    choices.filter((choice) => choice.disabledReason === null).map((choice) => choice.value)

  return (
    <div data-testid="format-controls" className="space-y-3.5">
      <div className="grid gap-x-6 gap-y-4 sm:grid-cols-2">
        <Field label="Sample rate" meta="kHz">
          {rateEditable ? (
            <ChoiceGroup
              label="Sample rate"
              choices={rateList}
              selected={currentRate}
              onPick={(rate) => {
                if (rate !== currentRate) setDialog({ kind: 'rate', value: rate })
              }}
            />
          ) : (
            <p className="text-[13px] tabular-nums">
              {kHz(device.sampleRate)}{' '}
              <span className="nf-meta block leading-4">
                {format.readOnlyReason ?? sampleRateNote(platform)}
              </span>
            </p>
          )}
        </Field>

        <Field
          label="Buffer"
          meta={
            format.bufferFrames === null
              ? unknown
              : bufferMs(format.bufferFrames, device.sampleRate)
          }
        >
          {bufferWritable ? (
            <ChoiceGroup
              label="Buffer"
              choices={buffers}
              selected={format.bufferFrames}
              onPick={(frames) => {
                if (linux) setDialog({ kind: 'buffer', value: frames })
                else void model.apply(setBufferFrames(device.id, frames))
              }}
            />
          ) : (
            <p className="text-[13px] tabular-nums">
              {bufferLabel}
              <span className="nf-meta block leading-4">
                {format.readOnlyReason ?? formatReadOnlyNote(platform, 'buffer')}
              </span>
            </p>
          )}
        </Field>

        <Field label="Bit depth" meta="what the device receives">
          {depthWritable ? (
            <ChoiceGroup
              label="Bit depth"
              choices={depths}
              selected={format.bitDepth}
              onPick={(bits) => {
                if (bits !== format.bitDepth) setDialog({ kind: 'bitDepth', value: bits })
              }}
            />
          ) : (
            <p className="text-[13px] tabular-nums">
              {format.bitDepth === null ? 'Unknown' : `${format.bitDepth}-bit`}
              <span className="nf-meta block leading-4">
                {format.readOnlyReason ?? formatReadOnlyNote(platform, 'bitDepth')}
              </span>
            </p>
          )}
        </Field>

        <Field label="Channels" meta="read-only">
          <p className="text-[13px]">{channelLabel(format.channels)}</p>
        </Field>
      </div>

      {error && (
        <p role="alert" className="nf-meta text-[var(--nf-color-feedback-danger)]">
          {error}
        </p>
      )}

      {platform === 'win' && (
        <Button
          type="button"
          variant="secondary"
          size="sm"
          onClick={() =>
            void hostOpenSystemSettings('sound').catch((caught: unknown) =>
              onNotice(messageOf(caught)),
            )
          }
        >
          Open Sound settings
        </Button>
      )}

      {dialog?.kind === 'rate' && (
        <FormatChangeDialog
          kind="rate"
          device={device}
          platform={platform}
          surveyActive={surveyActive}
          current={device.sampleRate}
          options={linux ? [...rateOptions(device), SYSTEM_DEFAULT] : rateOptions(device)}
          initial={dialog.value}
          onClose={() => setDialog(null)}
          onConfirm={async (rate) => {
            const next = await changeSampleRate(device.id, rate)
            onState(next)
            onNotice(
              rate === SYSTEM_DEFAULT
                ? `${device.name} uses the system rate again.`
                : `${device.name} is now ${kHz(rate)}. Every app using it changed.`,
            )
          }}
        />
      )}
      {dialog?.kind === 'bitDepth' && (
        <FormatChangeDialog
          kind="bitDepth"
          device={device}
          platform={platform}
          surveyActive={surveyActive}
          current={format.bitDepth}
          options={enabled(depths)}
          initial={dialog.value}
          onClose={() => setDialog(null)}
          onConfirm={(bits) => model.apply(setBitDepth(device.id, bits))}
        />
      )}
      {dialog?.kind === 'buffer' && (
        <FormatChangeDialog
          kind="buffer"
          device={device}
          platform={platform}
          surveyActive={surveyActive}
          current={format.bufferFrames}
          options={enabled(buffers)}
          initial={dialog.value}
          onClose={() => setDialog(null)}
          onConfirm={(frames) => model.apply(setBufferFrames(device.id, frames))}
        />
      )}
    </div>
  )
}

/**
 * The Format disclosure on a device row that is not in use. Its controls and
 * format read load only when it is opened.
 */
export function FormatDisclosure({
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
  const [open, setOpen] = useState(false)
  return (
    <details
      className="group mt-1.5"
      data-testid={`format-details-${device.id}`}
      onToggle={(event) => setOpen(event.currentTarget.open)}
    >
      <summary className="inline-flex cursor-pointer select-none items-center gap-1 rounded-full text-[12px] font-medium text-[var(--nf-color-text-secondary)] hover:text-foreground [&::-webkit-details-marker]:hidden">
        <ChevronRight
          className="h-3.5 w-3.5 transition-transform group-open:rotate-90"
          aria-hidden="true"
        />
        Format
      </summary>
      {open &&
        (device.connected ? (
          <FormatPanel
            device={device}
            platform={platform}
            surveyActive={surveyActive}
            onState={onState}
            onNotice={onNotice}
          />
        ) : (
          <p className="nf-meta mt-2">Connect this output to change its format.</p>
        ))}
    </details>
  )
}

function FormatPanel({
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
  return (
    <div className="nf-well mt-2.5 p-3.5">
      <FormatControls
        device={device}
        platform={platform}
        surveyActive={surveyActive}
        model={model}
        onState={onState}
        onNotice={onNotice}
      />
    </div>
  )
}
