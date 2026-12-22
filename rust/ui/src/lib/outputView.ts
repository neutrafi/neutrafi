import type { EqLibraryEntry, OutputSound, OutputSounds, ProfileSummary } from '../types'
import { defaultSettings, sameEq, usesGain } from './eq'
import type { OutputsState } from './outputsApi'
import { presetById } from './target'
import { targetPresetId } from './profiles'

/** One output the window can show, whether it plays, waits or is unplugged. */
export interface OutputEntry {
  /** Device uid or group id. Empty while the app knows no output. */
  id: string
  /** Outputs that share a name are numbered. */
  name: string
  kind: 'device' | 'group'
  connected: boolean
  playing: boolean
  sound: OutputSound
}

/** A new output: no correction, a flat target and a flat EQ, as `OutputSound::default`. */
export function newSound(): OutputSound {
  return {
    name: '',
    correction: null,
    target: { preset: 'flat' },
    eq: defaultSettings(),
    eqEntry: null,
  }
}

/** Whether nothing is set for the output, as `OutputSound::is_new`. */
export function isNewSound(sound: OutputSound): boolean {
  return JSON.stringify({ ...sound, name: '' }) === JSON.stringify(newSound())
}

function numberSharedNames(entries: OutputEntry[]): OutputEntry[] {
  return entries.map((entry) => {
    const shared = entries
      .filter((other) => other.name === entry.name)
      .map((other) => other.id)
      .toSorted()
    return shared.length < 2
      ? entry
      : { ...entry, name: `${entry.name} (${shared.indexOf(entry.id) + 1})` }
  })
}

/** Connected outputs in system order, then groups, then the unplugged ones by name. */
export function outputEntries(
  state: OutputsState,
  { playing, sounds }: OutputSounds,
): OutputEntry[] {
  const entry = (
    id: string,
    name: string,
    kind: OutputEntry['kind'],
    connected: boolean,
  ): OutputEntry => ({
    id,
    name,
    kind,
    connected,
    playing: id === playing,
    sound: sounds[id] ?? newSound(),
  })
  const devices = state.devices
    .filter((device) => device.kind === 'output')
    .map((device) => entry(device.id, device.name, 'device', device.connected))
  const groups =
    state.capabilities?.groupPlayback === false
      ? []
      : state.groups.map((group) => entry(group.id, group.name, 'group', !group.error))
  const listed = new Set([...devices, ...groups].map(({ id }) => id))
  const gone = Object.entries(sounds)
    .filter(([id]) => id !== '' && !listed.has(id))
    .map(([id, sound]) => entry(id, sound.name || 'Unknown output', 'device', false))
    .toSorted((left, right) => left.name.localeCompare(right.name))
  return numberSharedNames([
    ...devices.filter(({ connected }) => connected),
    ...groups,
    ...devices.filter(({ connected }) => !connected),
    ...gone,
  ])
}

/** "Studio room", or "No correction". */
export function correctionLabel(
  sound: OutputSound,
  profiles: ReadonlyArray<ProfileSummary>,
): string {
  if (!sound.correction) return 'No correction'
  return profiles.find(({ id }) => id === sound.correction)?.name ?? 'Missing correction'
}

/** The name of the EQ, or what it holds: "Vocal", "3 bands", "Flat". */
export function eqLabel(sound: OutputSound, library: ReadonlyArray<EqLibraryEntry>): string {
  const saved = library.find(({ id }) => id === sound.eqEntry)
  if (saved) return sameEq(saved.eq, sound.eq) ? saved.name : `${saved.name} (edited)`
  const { parametric, graphic, preampDb } = sound.eq
  const bands = parametric.bands.filter(
    (band) => band.enabled && (!usesGain(band.kind) || band.gainDb !== 0),
  ).length
  if (bands > 0) return bands === 1 ? '1 band' : `${bands} bands`
  if (graphic.bandsDb.some((gain) => gain !== 0)) return 'Graphic'
  return preampDb === 0 ? 'Flat' : 'Preamp only'
}

/** The target of the output. A room correction is designed to its own. */
export function targetLabel(sound: OutputSound, profiles: ReadonlyArray<ProfileSummary>): string {
  const correction = profiles.find(({ id }) => id === sound.correction)
  if (correction?.kind === 'room') return 'From the correction'
  return presetById(targetPresetId(sound.target)).name
}
