import { AlertTriangle } from 'lucide-react'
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
  onClose,
  onConfirm,
}: {
  device: AudioDevice
  surveyActive: boolean
  onClose: () => void
  onConfirm: (rate: number) => Promise<void>
}) {
  const rates =
    device.sampleRates && device.sampleRates.length > 0 ? device.sampleRates : SAMPLE_RATES
  const preferred = device.sampleRate === 96_000 ? 48_000 : 96_000
  const [rate, setRate] = useState<number>(
    rates.includes(preferred)
      ? preferred
      : (rates.find((value) => value !== device.sampleRate) ?? rates[0]),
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
          <Button type="button" variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button type="button" onClick={() => void submit()} disabled={busy || surveyActive}>
            {busy ? 'Changing…' : 'Change'}
          </Button>
        </>
      }
    >
      <div className="flex items-start gap-2 rounded-field bg-[var(--nf-color-feedback-warning-surface)] px-3 py-2 text-[10px] leading-4 text-[var(--nf-color-feedback-warning)]">
        <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
        <p>
          This affects every app using this device and may interrupt playback. Neutrafi does not
          keep a private rate; the OS device changes for everyone.
        </p>
      </div>

      <label className="mt-3 flex items-center justify-between gap-3 text-[11px] font-medium">
        New sample rate
        <select
          data-autofocus
          className="h-8 min-w-[130px] rounded-control border border-[var(--nf-color-border-strong)] bg-card px-2 text-[11px] text-foreground"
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
        <p className="mt-2 font-mono text-[10px] text-[var(--nf-color-feedback-warning)]">
          Finish or exit the measurement first. Rate changes are disabled while measuring.
        </p>
      )}
      {error && (
        <p
          role="alert"
          className="mt-2 rounded-field bg-[var(--nf-color-feedback-danger-surface)] px-2.5 py-1.5 text-[10px] text-[var(--nf-color-feedback-danger)]"
        >
          {error}
        </p>
      )}
    </AccessibleDialog>
  )
}
