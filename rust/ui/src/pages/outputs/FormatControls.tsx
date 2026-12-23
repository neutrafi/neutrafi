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
import { cn } from '@/lib/utils'
import {
  bufferChoices,
  bufferMs,
  bufferText,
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

interface ChoicesProps {
  label: string
  choices: Choice[]
  selected: number | null
  /** The value in use in words, for one that is not among the choices. */
  current: string
  onPick: (value: number) => void
}

function ChoiceGroup({ label, choices, selected, onPick }: ChoicesProps) {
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

/** The choices as a list of only what can be chosen, for the narrow tray window. */
function ChoiceSelect({ label, choices, selected, current, onPick }: ChoicesProps) {
  const open = choices.filter((choice) => choice.disabledReason === null)
  const value = selected ?? SYSTEM_DEFAULT
  return (
    <select
      className="nf-select w-full tabular-nums"
      aria-label={label}
      value={value}
      disabled={open.length === 0}
      onChange={(event) => onPick(Number(event.target.value))}
    >
      {!open.some((choice) => choice.value === value) && <option value={value}>{current}</option>}
      {open.map((choice) => (
        <option key={choice.value} value={choice.value}>
          {choice.label}
        </option>
      ))}
    </select>
  )
}

function Field({
  label,
  meta,
  compact = false,
  children,
}: {
  label: string
  meta?: string
  compact?: boolean
  children: ReactNode
}) {
  if (compact) {
    return (
      <div className="flex items-center justify-between gap-3">
        <span className="text-[12px] font-semibold">{label}</span>
        <div className="w-[190px] shrink-0">{children}</div>
      </div>
    )
  }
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
 * disclosure, and as rows of lists (`compact`) in the tray window. A control the
 * platform or device does not allow is shown read only, with the reason.
 */
export function FormatControls({
  device,
  platform,
  surveyActive,
  model,
  compact = false,
  onState,
  onNotice,
}: {
  device: AudioDevice
  platform: Platform
  surveyActive: boolean
  model: OutputFormatModel
  compact?: boolean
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
  const buffers = withDefault(
    bufferChoices(format, surveyActive).map((choice) =>
      compact ? { ...choice, label: bufferText(choice.value, device.sampleRate) } : choice,
    ),
  )
  const depths = withDefault(depthChoices(format, surveyActive))
  const unknown = linux ? 'Default' : 'Unknown'
  const bufferLabel =
    format.bufferFrames === null
      ? unknown
      : compact
        ? bufferText(format.bufferFrames, device.sampleRate)
        : `${format.bufferFrames} frames`
  const depthLabel = format.bitDepth === null ? 'Unknown' : `${format.bitDepth}-bit`
  const enabled = (choices: Choice[]) =>
    choices.filter((choice) => choice.disabledReason === null).map((choice) => choice.value)
  const Choices = compact ? ChoiceSelect : ChoiceGroup
  // A list leaves out what cannot be chosen, so only one with nothing left needs the reason.
  const blocked = disabledNote(
    [rateEditable ? rateList : [], bufferWritable ? buffers : [], depthWritable ? depths : []]
      .filter((choices) => enabled(choices).length === 0)
      .flat(),
  )

  return (
    <div data-testid="format-controls" className={compact ? 'space-y-2' : 'space-y-3.5'}>
      <div className={compact ? 'grid gap-2' : 'grid gap-x-6 gap-y-4 sm:grid-cols-2'}>
        <Field label="Sample rate" meta="kHz" compact={compact}>
          {rateEditable ? (
            <Choices
              label="Sample rate"
              choices={rateList}
              selected={currentRate}
              current={kHz(device.sampleRate)}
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
          compact={compact}
          meta={
            format.bufferFrames === null
              ? unknown
              : bufferMs(format.bufferFrames, device.sampleRate)
          }
        >
          {bufferWritable ? (
            <Choices
              label="Buffer"
              choices={buffers}
              selected={format.bufferFrames}
              current={bufferLabel}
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

        <Field label="Bit depth" meta="what the device receives" compact={compact}>
          {depthWritable ? (
            <Choices
              label="Bit depth"
              choices={depths}
              selected={format.bitDepth}
              current={depthLabel}
              onPick={(bits) => {
                if (bits !== format.bitDepth) setDialog({ kind: 'bitDepth', value: bits })
              }}
            />
          ) : (
            <p className="text-[13px] tabular-nums">
              {depthLabel}
              <span className="nf-meta block leading-4">
                {format.readOnlyReason ?? formatReadOnlyNote(platform, 'bitDepth')}
              </span>
            </p>
          )}
        </Field>

        {!compact && (
          <Field label="Channels" meta="read-only">
            <p className="text-[13px]">{channelLabel(format.channels)}</p>
          </Field>
        )}
      </div>
      {compact && blocked && <p className="nf-meta leading-4">{blocked}</p>}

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

/** The format controls with their own format read, loaded for one device. */
export function FormatPanel({
  device,
  platform,
  surveyActive,
  compact = false,
  onState,
  onNotice,
}: {
  device: AudioDevice
  platform: Platform
  surveyActive: boolean
  compact?: boolean
  onState: (state: OutputsState) => void
  onNotice: (message: string) => void
}) {
  const model = useOutputFormat(device.id, device.sampleRate)
  return (
    <div className={cn(!compact && 'nf-well mt-2.5 p-3.5')}>
      <FormatControls
        device={device}
        platform={platform}
        surveyActive={surveyActive}
        model={model}
        compact={compact}
        onState={onState}
        onNotice={onNotice}
      />
    </div>
  )
}
