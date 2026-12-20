import { AlertTriangle, CircleAlert } from 'lucide-react'
import { useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import { SAMPLE_RATES, SYSTEM_DEFAULT, type AudioDevice } from '@/lib/outputsApi'
import type { Platform } from '@/lib/platform'

export type FormatChangeKind = 'rate' | 'bitDepth' | 'buffer'

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

/** The rates the dialog offers: the device's own list, or the standard rates. */
export function rateOptions(device: AudioDevice): number[] {
  return device.sampleRates && device.sampleRates.length > 0
    ? device.sampleRates
    : [...SAMPLE_RATES]
}

function label(kind: FormatChangeKind, value: number): string {
  if (value === SYSTEM_DEFAULT) return 'Default'
  if (kind === 'rate') return `${(value / 1000).toFixed(1)} kHz`
  if (kind === 'buffer') return `${value} frames`
  return `${value}-bit`
}

const NOUN: Record<FormatChangeKind, string> = {
  rate: 'Sample rate',
  bitDepth: 'Bit depth',
  buffer: 'Buffer',
}

const TITLE: Record<FormatChangeKind, string> = {
  rate: 'Change output sample rate?',
  bitDepth: 'Change output bit depth?',
  buffer: 'Change output buffer?',
}

const TEST_ID: Record<FormatChangeKind, string> = {
  rate: 'sample-rate-dialog',
  bitDepth: 'bit-depth-dialog',
  buffer: 'buffer-dialog',
}

/** The warning lines for a change, by platform and kind. */
function notes(kind: FormatChangeKind, platform: Platform, value: number): string[] {
  if (platform === 'linux') {
    const lines = [
      'Changing this restarts the sound server. All sound stops for a moment.',
      "Neutrafi saves this in the sound server's settings, so it stays after Neutrafi quits.",
    ]
    if (value === SYSTEM_DEFAULT) lines.push("Default removes Neutrafi's setting for this output.")
    return lines
  }
  if (kind === 'rate') {
    return [
      'This affects every app using this device and may interrupt playback. Neutrafi does not keep a private rate; the OS device changes for everyone.',
    ]
  }
  if (kind === 'bitDepth') {
    return [
      'This affects every app using this device and may interrupt playback. The bit depth stays on the device for every app after Neutrafi quits.',
    ]
  }
  return ['This affects every app using this device and may interrupt playback.']
}

/**
 * Confirms a sample rate, bit depth or buffer change: each affects every app
 * using the device, so each asks first. On Linux the change restarts the sound
 * server, and the dialog says so.
 */
export function FormatChangeDialog({
  kind,
  device,
  platform,
  surveyActive,
  current,
  options,
  initial,
  onClose,
  onConfirm,
}: {
  kind: FormatChangeKind
  device: AudioDevice
  platform: Platform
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
  const preferred = kind === 'rate' ? (current === 96_000 ? 48_000 : 96_000) : undefined
  const fallback = options.find((value) => value !== current) ?? options[0]
  const [value, setValue] = useState<number>(
    initial ?? (preferred !== undefined && options.includes(preferred) ? preferred : fallback),
  )
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const noun = NOUN[kind]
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
      title={TITLE[kind]}
      description={`Change ${device.name}${from} to ${label(kind, value)}?`}
      eyebrow="Outputs"
      onClose={onClose}
      testId={TEST_ID[kind]}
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
        <div className="space-y-1.5">
          {notes(kind, platform, value).map((line) => (
            <p key={line}>{line}</p>
          ))}
        </div>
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
