import { describe, expect, it } from 'vitest'
import type { EqLibraryEntry, OutputSound, ProfileSummary } from '@/types'
import { defaultBand, defaultSettings } from './eq'
import { correctionLabel, eqLabel, newSound, outputEntries, targetLabel } from './outputView'
import type { AudioDevice, OutputsState } from './outputsApi'

function device(id: string, name: string, connected = true): AudioDevice {
  return { id, name, kind: 'output', connected } as AudioDevice
}

function state(devices: AudioDevice[], patch: Partial<OutputsState> = {}): OutputsState {
  return { devices, groups: [], ...patch } as unknown as OutputsState
}

function sound(patch: Partial<OutputSound> = {}): OutputSound {
  return { ...newSound(), ...patch }
}

describe('the outputs the window can show', () => {
  it('numbers outputs that share a name the same way in every order', () => {
    const devices = [device('usb-b', 'DAC'), device('usb-a', 'DAC'), device('hdmi', 'TV')]
    const names = (list: AudioDevice[]) =>
      Object.fromEntries(
        outputEntries(state(list), { playing: 'hdmi', sounds: {} }).map(({ id, name }) => [
          id,
          name,
        ]),
      )
    expect(names(devices)).toEqual({ 'usb-a': 'DAC (1)', 'usb-b': 'DAC (2)', hdmi: 'TV' })
    expect(names(devices.toReversed())).toEqual(names(devices))
  })

  it('lists connected outputs, then groups, then the unplugged ones, and no inputs', () => {
    const input = { ...device('mic', 'Microphone'), kind: 'input' } as AudioDevice
    const entries = outputEntries(
      state([device('lost', 'Lost', false), input, device('main', 'Main')], {
        groups: [{ id: 'pair', name: 'Pair' }] as OutputsState['groups'],
      }),
      { playing: 'pair', sounds: { old: sound({ name: 'Old DAC' }), '': sound() } },
    )
    expect(entries.map(({ id, connected, playing }) => [id, connected, playing])).toEqual([
      ['main', true, false],
      ['pair', true, true],
      ['lost', false, false],
      ['old', false, false],
    ])
    expect(entries[3].name).toBe('Old DAC')
  })

  it('never shows the id of an output whose name is unknown', () => {
    const sounds = { 'usb:0x1234': sound(), 'usb:0x5678': sound() }
    const entries = outputEntries(state([]), { playing: 'usb:0x1234', sounds })
    expect(entries.map(({ name }) => name)).toEqual(['Unknown output (1)', 'Unknown output (2)'])
  })

  it('hides groups where they cannot play', () => {
    const entries = outputEntries(
      state([device('main', 'Main')], {
        groups: [{ id: 'pair', name: 'Pair' }] as OutputsState['groups'],
        capabilities: { groupPlayback: false } as OutputsState['capabilities'],
      }),
      { playing: 'main', sounds: {} },
    )
    expect(entries.map(({ id }) => id)).toEqual(['main'])
  })

  it('keeps every one of 100 stored outputs, and gives a new output a flat sound', () => {
    const sounds = Object.fromEntries(
      Array.from({ length: 100 }, (_, index) => [`dac-${index}`, sound({ name: `DAC ${index}` })]),
    )
    const entries = outputEntries(state([device('new', 'New')]), { playing: 'new', sounds })
    expect(entries).toHaveLength(101)
    expect(entries[0]).toMatchObject({ id: 'new', playing: true, sound: newSound() })
  })
})

describe('the labels of a sound', () => {
  const profiles = [
    { id: 'room', name: 'Studio room', kind: 'room', meta: '' },
    { id: 'hp', name: 'HD 600', kind: 'headphone', meta: '' },
  ] satisfies ProfileSummary[]

  it('names the correction and says when there is none', () => {
    expect(correctionLabel(sound(), profiles)).toBe('No correction')
    expect(correctionLabel(sound({ correction: 'hp' }), profiles)).toBe('HD 600')
    expect(correctionLabel(sound({ correction: 'gone' }), profiles)).toBe('Missing correction')
  })

  it('takes the target from a room correction, which is designed to one', () => {
    const target = { preset: 'bassForward' } as const
    expect(targetLabel(sound({ correction: 'hp', target }), profiles)).toBe('Bass-forward')
    expect(targetLabel(sound({ correction: 'room', target }), profiles)).toBe('From the correction')
  })

  it('names a saved EQ, else says what it holds', () => {
    const flat = defaultSettings()
    const vocal = { id: 'eq-1', name: 'Vocal', eq: flat } as EqLibraryEntry
    expect(eqLabel(sound({ eqEntry: 'eq-1' }), [vocal])).toBe('Vocal')
    expect(eqLabel(sound({ eqEntry: 'eq-1', eq: { ...flat, preampDb: -3 } }), [vocal])).toBe(
      'Vocal (edited)',
    )
    expect(eqLabel(sound({ eqEntry: 'deleted' }), [vocal])).toBe('Flat')
    expect(eqLabel(sound({ eq: { ...flat, preampDb: -3 } }), [])).toBe('Preamp only')
    const bands = [3, 0, 2].map((gainDb) => ({ ...defaultBand(), gainDb }))
    expect(eqLabel(sound({ eq: { ...flat, parametric: { ...flat.parametric, bands } } }), [])).toBe(
      '2 bands',
    )
  })
})
