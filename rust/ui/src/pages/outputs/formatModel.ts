import { SYSTEM_DEFAULT, type AudioDevice, type OutputFormat } from '@/lib/outputsApi'

/** Buffer sizes offered in frames; a device range disables the ones outside it. */
const BUFFER_CHOICES = [32, 64, 128, 256, 512, 1024, 2048] as const
/** Standard rates; a rate the device does not report is shown and disabled. */
const RATE_CHOICES = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000] as const
const DEPTH_CHOICES = [16, 24, 32] as const

const MEASURING_REASON = 'Finish or exit the measurement first.'

export interface Choice {
  value: number
  label: string
  /** Why the choice is unavailable, or null when it can be chosen. */
  disabledReason: string | null
}

/** The Default choice a Linux control adds: it removes Neutrafi's setting. */
export function withSystemDefault(choices: Choice[], surveyActive: boolean): Choice[] {
  const disabledReason = surveyActive ? MEASURING_REASON : null
  return [...choices, { value: SYSTEM_DEFAULT, label: 'Default', disabledReason }]
}

export function kHz(rate: number): string {
  return `${(rate / 1000).toFixed(1)} kHz`
}

/** Buffer length in milliseconds at the given sample rate. */
export function bufferMs(frames: number, rate: number): string {
  return `${((frames / rate) * 1000).toFixed(1)} ms`
}

/** A buffer in words, e.g. "256 frames (5.3 ms)". */
export function bufferText(frames: number, rate: number): string {
  return `${frames} frames${rate > 0 ? ` (${bufferMs(frames, rate)})` : ''}`
}

export function channelLabel(channels: number): string {
  if (channels === 1) return 'Mono'
  if (channels === 2) return 'Stereo'
  return `${channels} channels`
}

/** Signed dB with a true minus sign, for headroom and gain text. */
export function formatDb(value: number): string {
  return `${value < 0 ? '−' : ''}${Math.abs(value).toFixed(1)} dB`
}

/** The same for every value, so the note under a group says it once. */
const NOT_OFFERED = 'Greyed-out values are not offered by this device.'

export function rateChoices(device: AudioDevice, surveyActive: boolean): Choice[] {
  const offered = device.sampleRates ?? []
  return RATE_CHOICES.map((rate) => {
    const isOffered = offered.some((candidate) => Math.abs(candidate - rate) < 0.5)
    let disabledReason: string | null = null
    if (surveyActive) disabledReason = MEASURING_REASON
    else if (offered.length === 0) disabledReason = 'This device does not report its rates.'
    else if (!isOffered) disabledReason = NOT_OFFERED
    return { value: rate, label: kHz(rate), disabledReason }
  })
}

export function bufferChoices(format: OutputFormat, surveyActive: boolean): Choice[] {
  const range = format.bufferFramesRange
  return BUFFER_CHOICES.map((frames) => {
    let disabledReason: string | null = null
    if (surveyActive) disabledReason = MEASURING_REASON
    else if (range && (frames < range.min || frames > range.max)) {
      disabledReason = `Outside this device's range (${range.min}–${range.max} frames).`
    }
    return { value: frames, label: `${frames}`, disabledReason }
  })
}

export function depthChoices(format: OutputFormat, surveyActive: boolean): Choice[] {
  return DEPTH_CHOICES.map((bits) => {
    let disabledReason: string | null = null
    if (surveyActive) disabledReason = MEASURING_REASON
    else if (!format.availableBitDepths.includes(bits)) {
      disabledReason = NOT_OFFERED
    }
    return { value: bits, label: `${bits}-bit`, disabledReason }
  })
}

/** The distinct reasons behind the disabled choices, for one line under a group. */
export function disabledNote(choices: Choice[]): string | null {
  const reasons = [...new Set(choices.map((choice) => choice.disabledReason).filter(Boolean))]
  return reasons.length > 0 ? reasons.join(' ') : null
}
