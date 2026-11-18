/**
 * Mock data and pure helpers for the Check tab (S-CHK-*).
 *
 * The emulation itself belongs to the audio engine. These helpers keep the
 * selection rules — including the four-device cap — in one testable place.
 */

export type TranslationProvenance = 'built-in' | 'your-file'

export interface TranslationDevice {
  id: string
  name: string
  provenance: TranslationProvenance
  summary: string
  detail: string
  kind: 'built-in' | 'user-file'
  broken?: boolean
}

export const MAX_TRANSLATION_DEVICES = 4

export const TRANSLATION_DEVICES: ReadonlyArray<TranslationDevice> = [
  {
    id: 'laptop',
    name: 'Laptop',
    provenance: 'built-in',
    summary: 'Small sealed speakers, thin bass',
    detail: 'Original parametric approximation · not a measured device.',
    kind: 'built-in',
  },
  {
    id: 'phone',
    name: 'Phone',
    provenance: 'built-in',
    summary: 'Mono-ish, 500 Hz–8 kHz',
    detail: 'Original parametric approximation · not a measured device.',
    kind: 'built-in',
  },
  {
    id: 'earbuds',
    name: 'Earbuds',
    provenance: 'built-in',
    summary: 'Sealed fit, lifted 2–5 kHz',
    detail: 'Original parametric approximation · not a measured device.',
    kind: 'built-in',
  },
  {
    id: 'car',
    name: 'Car',
    provenance: 'built-in',
    summary: 'Cabin gain, 60–120 Hz',
    detail: 'Original parametric approximation · not a measured device.',
    kind: 'built-in',
  },
  {
    id: 'club',
    name: 'Club PA',
    provenance: 'built-in',
    summary: 'Sub-heavy, long low end',
    detail: 'Original parametric approximation · not a measured device.',
    kind: 'built-in',
  },
  {
    id: 'tv',
    name: 'TV bar',
    provenance: 'built-in',
    summary: 'Thin, narrow stereo image',
    detail: 'Original parametric approximation · not a measured device.',
    kind: 'built-in',
  },
  {
    id: 'cube',
    name: 'Mix cube',
    provenance: 'built-in',
    summary: 'Mid-forward, no sub',
    detail: 'Original parametric approximation · not a measured device.',
    kind: 'built-in',
  },
  {
    id: 'my-file',
    name: 'Your file',
    provenance: 'your-file',
    summary: 'Missing file',
    detail: 'Relink the user IR to use this card.',
    kind: 'user-file',
    broken: true,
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

export interface CompareSettings {
  mono: boolean
  solo: 'both' | 'left' | 'right'
  referenceLevel: boolean
  referenceSpl: number
  note: string
}

export const DEFAULT_COMPARE_SETTINGS: CompareSettings = {
  mono: false,
  solo: 'both',
  referenceLevel: false,
  referenceSpl: 85,
  note: '',
}

/** The mock comparison path is always level-matched within ±0.5 dB. */
export const COMPARE_LEVEL_MATCH_DB = 0.2
export const COMPARE_PEAK_DBFS = -8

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
      `Reference level: ${settings.referenceLevel ? `${settings.referenceSpl} dB SPL` : 'off'}`,
      `Level match: ${COMPARE_LEVEL_MATCH_DB.toFixed(1)} dB`,
      `Peak: ${COMPARE_PEAK_DBFS.toFixed(1)} dBFS`,
      `Note: ${settings.note.trim() || '(none)'}`,
      'No audio, track metadata or identifiers are included.',
    ],
  }
}
