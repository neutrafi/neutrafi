import type { CorrectionSnapshot, OutputSound, OutputSounds, Profile, TargetRef } from '../../types'
import { newSound } from '../outputView'
import { correctionSettingsFromProfile, correctionSnapshot } from './mockCorrection'
import { emitMockCorrection, emitMockProfiles } from './mockEvents'
import { clone } from './mockParse'
import { findProfile } from './mockProfiles'
import { mockState } from './mockState'

/** The sound of any output. The one that plays has its sound in the fields of `mockState`. */
export function soundOf(output: string): OutputSound {
  if (output !== mockState.playing) return clone(mockState.otherSounds[output] ?? newSound())
  const active = mockState.profiles.find((profile) => profile.id === mockState.activeProfileId)
  return clone({
    name: mockState.playingName,
    correction: active && active.correction.mode !== 'none' ? active.id : null,
    target: mockState.target,
    eq: mockState.settings,
    eqEntry: mockState.eqEntryId,
  })
}

function setSound(output: string, sound: OutputSound): void {
  if (output !== mockState.playing) {
    mockState.otherSounds[output] = clone(sound)
    return
  }
  mockState.playingName = sound.name
  mockState.activeProfileId = sound.correction ?? 'flat'
  mockState.target = clone(sound.target)
  mockState.settings = clone(sound.eq)
  mockState.eqEntryId = sound.eqEntry
  mockState.correction.design = correctionSettingsFromProfile(
    sound.correction ? findProfile(sound.correction) : null,
  )
}

/** Change the sound of an output where it lives, and tell every view. */
export function editSound(output: string, patch: Partial<OutputSound>): void {
  setSound(output, { ...soundOf(output), ...patch })
  emitMockCorrection(correctionSnapshot())
}

function outputSounds(): OutputSounds {
  const playing = mockState.playing
  return { playing, sounds: { ...clone(mockState.otherSounds), [playing]: soundOf(playing) } }
}

/** What the Correction stage plays, or with an output what it would play there. */
export function snapshotOf(output: string | null): CorrectionSnapshot {
  if (output === null || output === mockState.playing) return correctionSnapshot()
  const sound = soundOf(output)
  const stage = {
    on: mockState.correction.on,
    design: correctionSettingsFromProfile(sound.correction ? findProfile(sound.correction) : null),
    preview: null,
    bypassed: false,
    keepEq: false,
    compareOffsetDb: 0,
  }
  return correctionSnapshot(stage, sound.eq, output, sound.target, sound.correction ?? 'flat')
}

/** Load the sound of `output`, which plays from now on. */
export function playOn(output: string): void {
  if (output === mockState.playing) return
  const next = soundOf(output)
  mockState.otherSounds[mockState.playing] = soundOf(mockState.playing)
  delete mockState.otherSounds[output]
  mockState.playing = output
  mockState.eqAudition = null
  mockState.correction.preview = null
  mockState.correction.compareOffsetDb = 0
  if (mockState.correction.keepEq) mockState.correction.bypassed = false
  setSound(output, next)
  emitMockCorrection(correctionSnapshot())
  emitMockProfiles()
}

/** Give an output, or the one that plays, the correction of a profile. */
export function setCorrection(output: string | null, profile: Profile): void {
  const correction = profile.correction.mode === 'none' ? null : profile.id
  editSound(output ?? mockState.playing, { correction })
  emitMockProfiles()
}

/** The outputs that used a deleted profile have no correction from now on. */
export function forgetProfile(id: string): void {
  for (const output of [mockState.playing, ...Object.keys(mockState.otherSounds)]) {
    if (soundOf(output).correction === id) editSound(output, { correction: null })
  }
}

export const soundCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  outputs_sounds: () => outputSounds(),
  outputs_set_target: (args) => {
    editSound(String(args.output), { target: args.target as TargetRef })
    return outputSounds()
  },
  outputs_copy_sound: (args) => {
    const { target, eq, eqEntry } = soundOf(String(args.from))
    editSound(String(args.to), { target, eq, eqEntry })
    return outputSounds()
  },
  outputs_forget_sound: (args) => {
    const output = String(args.output)
    if (output === mockState.playing) {
      mockState.eqAudition = null
      setSound(output, { ...newSound(), name: mockState.playingName })
    } else delete mockState.otherSounds[output]
    emitMockCorrection(correctionSnapshot())
    emitMockProfiles()
    return outputSounds()
  },
}
