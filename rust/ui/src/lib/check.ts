/**
 * Data and pure helpers for the Check tab (S-CHK-*).
 *
 * The audio itself runs in the desktop Check stage (check_commands.rs). These
 * helpers keep the selection rules — including the four-device cap — and the
 * mapping from page controls to `CheckSettings` in one testable place.
 */
import type { CheckSettings } from '../types'

export type TranslationProvenance = 'built-in' | 'your-file'

export interface TranslationDevice {
  id: string
  name: string
  provenance: TranslationProvenance
  summary: string
  detail: string
  kind: 'built-in' | 'user-file'
}

export const MAX_TRANSLATION_DEVICES = 4

/** The id of the card that plays the user's own filter file. */
export const USER_FILE_DEVICE_ID = 'my-file'

const BUILT_IN_DETAIL = 'Original parametric approximation · not a measured device.'

/** Built-in ids match `BUILT_IN_DEVICES` in check_commands.rs. */
export const TRANSLATION_DEVICES: ReadonlyArray<TranslationDevice> = [
  {
    id: 'laptop',
    name: 'Laptop',
    provenance: 'built-in',
    summary: 'Small sealed speakers, thin bass',
    detail: BUILT_IN_DETAIL,
    kind: 'built-in',
  },
  {
    id: 'phone',
    name: 'Phone',
    provenance: 'built-in',
    summary: 'Mono-ish, 500 Hz–8 kHz',
    detail: BUILT_IN_DETAIL,
    kind: 'built-in',
  },
  {
    id: 'earbuds',
    name: 'Earbuds',
    provenance: 'built-in',
    summary: 'Sealed fit, lifted 2–5 kHz',
    detail: BUILT_IN_DETAIL,
    kind: 'built-in',
  },
  {
    id: 'car',
    name: 'Car',
    provenance: 'built-in',
    summary: 'Cabin gain, 60–120 Hz',
    detail: BUILT_IN_DETAIL,
    kind: 'built-in',
  },
  {
    id: 'club',
    name: 'Club PA',
    provenance: 'built-in',
    summary: 'Sub-heavy, long low end',
    detail: BUILT_IN_DETAIL,
    kind: 'built-in',
  },
  {
    id: 'tv',
    name: 'TV bar',
    provenance: 'built-in',
    summary: 'Thin, narrow stereo image',
    detail: BUILT_IN_DETAIL,
    kind: 'built-in',
  },
  {
    id: 'cube',
    name: 'Mix cube',
    provenance: 'built-in',
    summary: 'Mid-forward, no sub',
    detail: BUILT_IN_DETAIL,
    kind: 'built-in',
  },
  {
    id: USER_FILE_DEVICE_ID,
    name: 'Your file',
    provenance: 'your-file',
    summary: 'Equalizer APO filter text',
    detail: 'Filters from the file you chose. Kept only while this screen is open.',
    kind: 'user-file',
  },
]

export interface TranslationSelectionResult {
  selection: string[]
  accepted: boolean
  message: string | null
}

/**
 * Toggle one device while enforcing the four-card cap. Selecting a fifth
 * returns the unchanged selection and a sentence the UI can show inline.
 */
export function toggleTranslationDevice(
  selection: readonly string[],
  id: string,
  max = MAX_TRANSLATION_DEVICES,
): TranslationSelectionResult {
  const device = TRANSLATION_DEVICES.find((candidate) => candidate.id === id)
  if (!device) {
    return { selection: [...selection], accepted: false, message: 'That device is not available.' }
  }
  if (selection.includes(id)) {
    return {
      selection: selection.filter((candidate) => candidate !== id),
      accepted: true,
      message: null,
    }
  }
  if (selection.length >= max) {
    return {
      selection: [...selection],
      accepted: false,
      message: `Up to ${max} devices at once. Deselect one first.`,
    }
  }
  return { selection: [...selection, id], accepted: true, message: null }
}

export function activeTranslationDevice(
  selection: readonly string[],
  index: number,
): TranslationDevice | null {
  if (selection.length === 0) return null
  const id = selection[((index % selection.length) + selection.length) % selection.length]
  return TRANSLATION_DEVICES.find((device) => device.id === id) ?? null
}

export function cycleTranslationDevice(
  selection: readonly string[],
  index: number,
  direction: 1 | -1,
): number {
  if (selection.length === 0) return 0
  const length = selection.length
  return (((index + direction) % length) + length) % length
}

/** The plain path: no override. */
export const IDLE_CHECK: CheckSettings = { mix: 'stereo', offsetDb: 0, device: null }

/** The Check stage's level offset range, in dB (check_commands.rs). */
export const MIN_CHECK_OFFSET_DB = -40
export const MAX_CHECK_OFFSET_DB = 6

/** What Translation Check asks the stage to play for one device card. */
export function translationCheckSettings(
  device: TranslationDevice | null,
  offsetDb: number,
  file: { name: string; text: string } | null,
): CheckSettings {
  if (!device) return IDLE_CHECK
  if (device.kind === 'user-file') {
    return file
      ? { mix: 'stereo', offsetDb, device: { kind: 'file', name: file.name, text: file.text } }
      : IDLE_CHECK
  }
  return { mix: 'stereo', offsetDb, device: { kind: 'builtIn', id: device.id } }
}

export interface CompareSettings {
  mono: boolean
  solo: 'both' | 'left' | 'right'
  referenceLevel: boolean
  /** Fixed attenuation the reference level plays at, in dB (< 0). */
  referenceDb: number
  note: string
}

export const DEFAULT_COMPARE_SETTINGS: CompareSettings = {
  mono: false,
  solo: 'both',
  referenceLevel: false,
  referenceDb: -10,
  note: '',
}

/** What Compare asks the stage to play. Solo wins over mono. */
export function compareCheckSettings(settings: CompareSettings): CheckSettings {
  return {
    mix: settings.solo !== 'both' ? settings.solo : settings.mono ? 'mono' : 'stereo',
    offsetDb: settings.referenceLevel ? settings.referenceDb : 0,
    device: null,
  }
}

function formatDb(db: number): string {
  return `${db > 0 ? '+' : ''}${db.toFixed(1)} dB`
}

/** Header pill text for an active override, or null when nothing is changed. */
export function checkSummary(settings: CheckSettings): string | null {
  const parts: string[] = []
  const device = settings.device
  if (device?.kind === 'builtIn') {
    parts.push(
      TRANSLATION_DEVICES.find((candidate) => candidate.id === device.id)?.name ?? device.id,
    )
  } else if (device?.kind === 'file') {
    parts.push(device.name || 'Your file')
  }
  if (settings.mix === 'mono') parts.push('Mono')
  if (settings.mix === 'left') parts.push('Solo L')
  if (settings.mix === 'right') parts.push('Solo R')
  if (settings.offsetDb !== 0) parts.push(formatDb(settings.offsetDb))
  return parts.length > 0 ? `Check · ${parts.join(' · ')}` : null
}

export interface CompareReport {
  title: string
  lines: string[]
}

export function buildCompareReport(settings: CompareSettings): CompareReport {
  const solo = settings.solo === 'both' ? 'Both' : settings.solo === 'left' ? 'Left' : 'Right'
  return {
    title: 'Neutrafi check report',
    lines: [
      `Mono: ${settings.mono ? 'on' : 'off'}`,
      `Solo: ${solo}`,
      `Reference level: ${settings.referenceLevel ? `${formatDb(settings.referenceDb)} (relative)` : 'off'}`,
      `Note: ${settings.note.trim() || '(none)'}`,
      'No audio, track metadata or identifiers are included.',
    ],
  }
}
