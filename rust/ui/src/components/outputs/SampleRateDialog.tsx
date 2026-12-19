import { AlertTriangle, CircleAlert } from 'lucide-react'
import { useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import { SAMPLE_RATES, type AudioDevice } from '@/lib/outputsApi'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

export function SampleRateDialog({
  device,
  surveyActive,
  initialRate,
  onClose,
  onConfirm,
}: {
  device: AudioDevice
  surveyActive: boolean
  /** Preselected rate, when the caller already chose one. */
  initialRate?: number
  onClose: () => void
  onConfirm: (rate: number) => Promise<void>
}) {
  const rates =
    device.sampleRates && device.sampleRates.length > 0 ? device.sampleRates : SAMPLE_RATES
  const preferred = device.sampleRate === 96_000 ? 48_000 : 96_000
  const [rate, setRate] = useState<number>(
    initialRate ??
      (rates.includes(preferred)
        ? preferred
        : (rates.find((value) => value !== device.sampleRate) ?? rates[0])),
  )
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const submit = async () => {
    setBusy(true)
    setError(null)
    try {
      await onConfirm(rate)
      onClose()
    } catch (caught) {
      setError(messageOf(caught))
    } finally {
      setBusy(false)
    }
  }

  return (
    <AccessibleDialog
      title="Change output sample rate?"
      description={`Change ${device.name} from ${(device.sampleRate / 1000).toFixed(1)} kHz to ${(rate / 1000).toFixed(1)} kHz?`}
      eyebrow="Outputs"
      onClose={onClose}
      testId="sample-rate-dialog"
      closeLabel="Close sample rate"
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
          This affects every app using this device and may interrupt playback. Neutrafi does not
          keep a private rate; the OS device changes for everyone.
        </p>
      </div>

      <label className="mt-4 flex items-center justify-between gap-3 text-[13px] font-medium">
        New sample rate
        <select
          data-autofocus
          className="nf-select min-w-[140px]"
          aria-label="New sample rate"
          value={rate}
          disabled={busy || surveyActive}
          onChange={(event) => setRate(Number(event.target.value))}
        >
          {rates.map((value) => (
            <option key={value} value={value}>
              {(value / 1000).toFixed(1)} kHz
            </option>
          ))}
        </select>
      </label>

      {surveyActive && (
        <p className="mt-2 text-[12px] font-medium text-[var(--nf-color-feedback-warning)]">
          Finish or exit the measurement first. Rate changes are disabled while measuring.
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
