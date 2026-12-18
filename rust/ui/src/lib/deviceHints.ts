/**
 * Setup-step guesses: which input is the measurement mic, and which saved
 * calibration file belongs to it. Pure apart from a small per-device memory of
 * the user's last "Which mic?" answer, so the setup card can confirm in one
 * step and fall back to the full pickers on "Change".
 */
import type { MeasureInputDevice } from './measureApi'
import type { MicLibrary, SavedMic } from './micLibrary'

export type InputKind = 'measurementMic' | 'interface' | 'other' | 'builtIn' | 'avoid'

export interface KnownMic {
  /** Stable model id, also used to match saved calibration files. */
  id: string
  label: string
}

const KNOWN_USB_MICS: ReadonlyArray<KnownMic & { pattern: RegExp }> = [
  { id: 'umik-1', label: 'miniDSP UMIK-1', pattern: /\bumik[-\s]?1\b/i },
  { id: 'umik-2', label: 'miniDSP UMIK-2', pattern: /\bumik[-\s]?2\b/i },
  { id: 'imm-6c', label: 'Dayton Audio iMM-6C', pattern: /\bimm[-\s]?6c?\b/i },
  { id: 'umm-6', label: 'Dayton Audio UMM-6', pattern: /\bumm[-\s]?6\b/i },
]

const AVOID_TRANSPORTS = new Set([
  'bluetooth',
  'airPlay',
  'virtual',
  'aggregate',
  'hdmi',
  'displayPort',
])
const INTERFACE_TRANSPORTS = new Set(['usb', 'thunderbolt', 'fireWire', 'pci'])
const RANK: Record<InputKind, number> = {
  measurementMic: 0,
  interface: 1,
  other: 2,
  builtIn: 3,
  avoid: 4,
}

/** The USB measurement mic a device or file name refers to, if any. */
export function knownMicFromName(name: string): KnownMic | null {
  const match = KNOWN_USB_MICS.find((mic) => mic.pattern.test(name))
  return match ? { id: match.id, label: match.label } : null
}

export function classifyInput(device: MeasureInputDevice): InputKind {
  if (knownMicFromName(device.name)) return 'measurementMic'
  if (device.transport === 'builtIn') return 'builtIn'
  if (AVOID_TRANSPORTS.has(device.transport)) return 'avoid'
  if (device.inputChannels >= 2 && INTERFACE_TRANSPORTS.has(device.transport)) return 'interface'
  return 'other'
}

export interface SetupGuess {
  /** Best input, or null when there is none. */
  input: MeasureInputDevice | null
  kind: InputKind | null
  /** USB measurement mic recognised by its device name. */
  knownMic: KnownMic | null
  /** Calibration file to use: the only one that fits, or the one remembered for this input. */
  savedMic: SavedMic | null
  /** Ask "Which mic?" from the library: several files fit, or the mic sits on an interface. */
  askWhichMic: boolean
  /** A recognised USB mic has no saved file for its model: offer to import one. */
  missingFile: boolean
}

const NO_GUESS: SetupGuess = {
  input: null,
  kind: null,
  knownMic: null,
  savedMic: null,
  askWhichMic: false,
  missingFile: false,
}

export function guessSetup(
  inputs: MeasureInputDevice[],
  library: MicLibrary,
  remembered: Record<string, string> = loadMicByDevice(),
): SetupGuess {
  const best = inputs
    .map((device, index) => ({ device, index, kind: classifyInput(device) }))
    .toSorted(
      (a, b) =>
        RANK[a.kind] - RANK[b.kind] ||
        Number(b.device.isDefault) - Number(a.device.isDefault) ||
        a.index - b.index,
    )[0]
  if (!best) return NO_GUESS
  const { device, kind } = best
  if (kind === 'builtIn' || kind === 'avoid') return { ...NO_GUESS, input: device, kind }
  const rememberedMic = library.mics.find((mic) => mic.id === remembered[device.uid]) ?? null
  const knownMic = knownMicFromName(device.name)
  if (knownMic) {
    const fits = library.mics.filter((mic) => knownMicFromName(mic.model)?.id === knownMic.id)
    const savedMic =
      rememberedMic && fits.includes(rememberedMic)
        ? rememberedMic
        : fits.length === 1
          ? fits[0]
          : null
    return {
      input: device,
      kind,
      knownMic,
      savedMic,
      askWhichMic: savedMic === null && fits.length > 1,
      missingFile: fits.length === 0,
    }
  }
  return {
    input: device,
    kind,
    knownMic: null,
    savedMic: rememberedMic,
    askWhichMic: rememberedMic === null && library.mics.length > 0,
    missingFile: false,
  }
}

export const MIC_BY_DEVICE_KEY = 'neutrafi.micByDevice.v1'

/** Never throws: a disabled or corrupt store reads as no memory. */
export function loadMicByDevice(): Record<string, string> {
  try {
    const raw = window.localStorage.getItem(MIC_BY_DEVICE_KEY)
    const parsed: unknown = raw ? JSON.parse(raw) : null
    if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) return {}
    return Object.fromEntries(
      Object.entries(parsed).filter(
        (entry): entry is [string, string] => typeof entry[1] === 'string',
      ),
    )
  } catch {
    return {}
  }
}

/** Remember the user's "Which mic?" answer for an input; `null` forgets it. */
export function rememberMicForDevice(deviceUid: string, micId: string | null): void {
  try {
    const map = loadMicByDevice()
    if (micId) map[deviceUid] = micId
    else delete map[deviceUid]
    window.localStorage.setItem(MIC_BY_DEVICE_KEY, JSON.stringify(map))
  } catch {
    /* a disabled store never breaks the setup step */
  }
}
