import { AlertTriangle, CircleAlert } from 'lucide-react'
import { useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import { SAMPLE_RATES, type AudioDevice } from '@/lib/outputsApi'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

/** The rates the dialog offers: the device's own list, or the standard rates. */
export function rateOptions(device: AudioDevice): number[] {
  return device.sampleRates && device.sampleRates.length > 0
    ? device.sampleRates
    : [...SAMPLE_RATES]
}

function label(kind: 'rate' | 'bitDepth', value: number): string {
  return kind === 'rate' ? `${(value / 1000).toFixed(1)} kHz` : `${value}-bit`
}

/**
 * Confirms a sample rate or bit depth change: both affect every app using the
 * device, so both ask first.
 */
export function FormatChangeDialog({
  kind,
  device,
  surveyActive,
  current,
  options,
  initial,
  onClose,
  onConfirm,
}: {
  kind: 'rate' | 'bitDepth'
  device: AudioDevice
  surveyActive: boolean
  /** The value now in use, or null when the device does not report it. */
  current: number | null
  /** The values the device offers. */
  options: number[]
  /** Preselected value, when the caller already chose one. */
  initial?: number
  onClose: () => void
  onConfirm: (value: number) => Promise<void>
}) {
  const isRate = kind === 'rate'
  const preferred = isRate ? (current === 96_000 ? 48_000 : 96_000) : undefined
  const fallback = options.find((value) => value !== current) ?? options[0]
  const [value, setValue] = useState<number>(
    initial ?? (preferred !== undefined && options.includes(preferred) ? preferred : fallback),
  )
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const noun = isRate ? 'Sample rate' : 'Bit depth'
  const from = current === null ? '' : ` from ${label(kind, current)}`

  const submit = async () => {
    setBusy(true)
    setError(null)
    try {
      await onConfirm(value)
      onClose()
    } catch (caught) {
      setError(messageOf(caught))
    } finally {
      setBusy(false)
    }
  }

  return (
    <AccessibleDialog
      title={isRate ? 'Change output sample rate?' : 'Change output bit depth?'}
      description={`Change ${device.name}${from} to ${label(kind, value)}?`}
      eyebrow="Outputs"
      onClose={onClose}
      testId={isRate ? 'sample-rate-dialog' : 'bit-depth-dialog'}
      closeLabel={`Close ${noun.toLowerCase()}`}
      widthClass="max-w-[440px]"
      footer={
        <>
          <Button type="button" variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button type="button" onClick={() => void submit()} disabled={busy || surveyActive}>
            {busy ? 'Changing…' : 'Change'}
          </Button>
        </>
      }
    >
      <div className="nf-note" data-tone="warning">
        <AlertTriangle aria-hidden="true" />
        <p>
          {isRate
            ? 'This affects every app using this device and may interrupt playback. Neutrafi does not keep a private rate; the OS device changes for everyone.'
            : 'This affects every app using this device and may interrupt playback. The bit depth stays on the device for every app after Neutrafi quits.'}
        </p>
      </div>

      <label className="mt-4 flex items-center justify-between gap-3 text-[13px] font-medium">
        New {noun.toLowerCase()}
        <select
          data-autofocus
          className="nf-select min-w-[140px]"
          aria-label={`New ${noun.toLowerCase()}`}
          value={value}
          disabled={busy || surveyActive}
          onChange={(event) => setValue(Number(event.target.value))}
        >
          {options.map((option) => (
            <option key={option} value={option}>
              {label(kind, option)}
            </option>
          ))}
        </select>
      </label>

      {surveyActive && (
        <p className="mt-2 text-[12px] font-medium text-[var(--nf-color-feedback-warning)]">
          Finish or exit the measurement first. {noun} changes are disabled while measuring.
        </p>
      )}
      {error && (
        <p role="alert" className="nf-note mt-3" data-tone="danger">
          <CircleAlert aria-hidden="true" />
          {error}
        </p>
      )}
    </AccessibleDialog>
  )
}
