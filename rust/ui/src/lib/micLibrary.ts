/**
 * The microphone calibration library: imported files live in `localStorage`
 * so every screen (Microphones, the survey, the hub) sees the same list and
 * the raw file text can be re-imported without picking the file again.
 */

export interface SavedMic {
  /** `${model}-${Date.now()}` */
  id: string
  model: string
  serial: string | null
  orientation: 0 | 30 | 90 | null
  sensitivityDb: number | null
  range: string
  points: number
  fileName: string
  /** The raw file text, needed to re-import it later. */
  calibrationText: string
  /** The paired phone a calibration made in the app belongs to. */
  phoneId?: string
  /** Lowercase hex SHA-256 of the file; older entries have none. */
  sha256?: string
  /** ISO date */
  addedAt: string
}

export interface MicLibrary {
  mics: SavedMic[]
  defaultId: string | null
}

export const MIC_LIBRARY_KEY = 'neutrafi.mics.v1'

/** First line of every file `room_phone_transfer` writes. */
export const PHONE_FILE_HEADER = '* Neutrafi phone mic calibration'

export function isPhoneCalibration(text: string): boolean {
  return text.startsWith(PHONE_FILE_HEADER)
}

function isSavedMic(value: unknown): value is SavedMic {
  if (typeof value !== 'object' || value === null) return false
  const mic = value as Partial<SavedMic>
  return (
    typeof mic.id === 'string' &&
    typeof mic.model === 'string' &&
    typeof mic.fileName === 'string' &&
    typeof mic.calibrationText === 'string'
  )
}

/** Never throws: a disabled or corrupt store reads as an empty library. */
export function loadMicLibrary(): MicLibrary {
  try {
    const raw = window.localStorage.getItem(MIC_LIBRARY_KEY)
    const parsed = raw ? (JSON.parse(raw) as Partial<MicLibrary>) : null
    const mics = Array.isArray(parsed?.mics) ? parsed.mics.filter(isSavedMic) : []
    const savedDefault = parsed?.defaultId
    const defaultId =
      savedDefault === null
        ? null
        : typeof savedDefault === 'string' && mics.some((mic) => mic.id === savedDefault)
          ? savedDefault
          : (mics[0]?.id ?? null)
    return { mics, defaultId }
  } catch {
    return { mics: [], defaultId: null }
  }
}

/** Never throws: a full store must not break the screen that saves to it. */
export function saveMicLibrary(library: MicLibrary): void {
  try {
    window.localStorage.setItem(MIC_LIBRARY_KEY, JSON.stringify(library))
  } catch {
    /* a disabled store never breaks the screen */
  }
}

function notifyChanged(): void {
  try {
    window.dispatchEvent(new Event('neutrafi:mics-changed'))
  } catch {
    /* ignore */
  }
}

/** Appends the mic, makes it default, saves and returns the new library. */
export function addMic(mic: Omit<SavedMic, 'id' | 'addedAt'>): MicLibrary {
  const library = loadMicLibrary()
  const existing = library.mics.find((item) => item.calibrationText === mic.calibrationText)
  if (existing) {
    const next: MicLibrary = { mics: library.mics, defaultId: existing.id }
    saveMicLibrary(next)
    notifyChanged()
    return next
  }
  const saved: SavedMic = {
    ...mic,
    id: `${mic.model}-${Date.now()}`,
    addedAt: new Date().toISOString(),
  }
  const next: MicLibrary = { mics: [...library.mics, saved], defaultId: saved.id }
  saveMicLibrary(next)
  notifyChanged()
  return next
}

/** Removes the mic; a removed default falls to the first remaining mic. */
export function removeMic(id: string): MicLibrary {
  const library = loadMicLibrary()
  const mics = library.mics.filter((mic) => mic.id !== id)
  const defaultId =
    library.defaultId === id || !mics.some((mic) => mic.id === library.defaultId)
      ? (mics[0]?.id ?? null)
      : library.defaultId
  const next: MicLibrary = { mics, defaultId }
  saveMicLibrary(next)
  notifyChanged()
  return next
}

export function setDefaultMic(id: string | null): MicLibrary {
  const library = loadMicLibrary()
  const next: MicLibrary = {
    mics: library.mics,
    defaultId:
      id === null
        ? null
        : library.mics.some((mic) => mic.id === id)
          ? id
          : (library.mics[0]?.id ?? null),
  }
  saveMicLibrary(next)
  notifyChanged()
  return next
}

export function defaultMic(library?: MicLibrary): SavedMic | null {
  const current = library ?? loadMicLibrary()
  return current.mics.find((mic) => mic.id === current.defaultId) ?? null
}

/**
 * The library entry of the file a survey uses. Files of two mics can share a
 * name, so the text decides; older drafts kept only the name.
 */
export function savedMicFor(
  library: MicLibrary,
  file: { fileName: string; calibrationText?: string },
): SavedMic | null {
  const match =
    file.calibrationText === undefined
      ? library.mics.findLast((mic) => mic.fileName === file.fileName)
      : library.mics.find((mic) => mic.calibrationText === file.calibrationText)
  return match ?? null
}
