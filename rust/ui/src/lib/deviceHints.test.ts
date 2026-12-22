import { beforeEach, describe, expect, it } from 'vitest'
import {
  calibrationFileFor,
  classifyInput,
  guessSetup,
  knownMicFromName,
  loadMicByDevice,
  MIC_BY_DEVICE_KEY,
  rememberMicForDevice,
} from '@/lib/deviceHints'
import type { MeasureInputDevice } from '@/lib/measureApi'
import { PHONE_FILE_HEADER, type MicLibrary, type SavedMic } from '@/lib/micLibrary'

function device(over: Partial<MeasureInputDevice>): MeasureInputDevice {
  return {
    uid: 'uid',
    name: 'Device',
    inputChannels: 1,
    outputChannels: 0,
    transport: 'usb',
    nominalSampleRate: 48000,
    availableSampleRates: [48000],
    isDefault: false,
    ...over,
  }
}

function saved(id: string, model: string, serial: string): SavedMic {
  return {
    id,
    model,
    serial,
    orientation: 0,
    sensitivityDb: null,
    range: '20–20000 Hz',
    points: 3,
    fileName: `${id}.txt`,
    calibrationText: `${id}\n`,
    addedAt: '2026-12-01T00:00:00.000Z',
  }
}

function library(...mics: SavedMic[]): MicLibrary {
  return { mics, defaultId: mics[0]?.id ?? null }
}

const MACBOOK = device({
  uid: 'builtin',
  name: 'MacBook Pro Microphone',
  transport: 'builtIn',
  isDefault: true,
})
const UMIK1 = device({ uid: 'umik1', name: 'Umik-1  Gain: 18dB', inputChannels: 2 })
const UMIK2 = device({ uid: 'umik2', name: 'UMIK-2' })
const SCARLETT = device({
  uid: 'scarlett',
  name: 'Scarlett 2i2 USB',
  inputChannels: 2,
  outputChannels: 2,
})
const AIRPODS = device({ uid: 'airpods', name: 'AirPods Pro', transport: 'bluetooth' })
const BLACKHOLE = device({
  uid: 'bh',
  name: 'BlackHole 2ch',
  transport: 'virtual',
  inputChannels: 2,
})
const YETI = device({ uid: 'yeti', name: 'Yeti Stereo Microphone' })

const FILE_A = saved('umik-a', 'UMIK-1', '7012345')
const FILE_B = saved('umik-b', 'UMIK-1', '7099999')
const FILE_XLR = saved('ecm', 'ECM8000', '')

describe('knownMicFromName', () => {
  it('recognises USB measurement mics by name', () => {
    expect(knownMicFromName('Umik-1  Gain: 18dB')?.id).toBe('umik-1')
    expect(knownMicFromName('UMIK-2')?.id).toBe('umik-2')
    expect(knownMicFromName('iMM-6C')?.id).toBe('imm-6c')
    expect(knownMicFromName('UMM-6')?.id).toBe('umm-6')
  })

  it('ignores other names', () => {
    expect(knownMicFromName('MacBook Pro Microphone')).toBeNull()
    expect(knownMicFromName('UMIK-10')).toBeNull()
    expect(knownMicFromName('ECM8000')).toBeNull()
  })
})

describe('classifyInput', () => {
  it('sorts devices into kinds', () => {
    expect(classifyInput(MACBOOK)).toBe('builtIn')
    expect(classifyInput(UMIK1)).toBe('measurementMic')
    expect(classifyInput(SCARLETT)).toBe('interface')
    expect(classifyInput(AIRPODS)).toBe('avoid')
    expect(classifyInput(BLACKHOLE)).toBe('avoid')
    expect(classifyInput(YETI)).toBe('other')
  })
})

describe('guessSetup', () => {
  it('has no guess without inputs', () => {
    expect(guessSetup([], library(), {}).input).toBeNull()
  })

  it('prefers a recognised mic and uses its only file', () => {
    const guess = guessSetup([MACBOOK, SCARLETT, UMIK1], library(FILE_XLR, FILE_A), {})
    expect(guess.input?.uid).toBe('umik1')
    expect(guess.knownMic?.id).toBe('umik-1')
    expect(guess.savedMic?.id).toBe('umik-a')
    expect(guess.askWhichMic).toBe(false)
    expect(guess.missingFile).toBe(false)
  })

  it('asks which file when several fit, unless one was remembered', () => {
    const files = library(FILE_A, FILE_B)
    const asked = guessSetup([UMIK1], files, {})
    expect(asked.savedMic).toBeNull()
    expect(asked.askWhichMic).toBe(true)
    const remembered = guessSetup([UMIK1], files, { umik1: 'umik-b' })
    expect(remembered.savedMic?.id).toBe('umik-b')
    expect(remembered.askWhichMic).toBe(false)
  })

  it('never offers a file made for another model', () => {
    const guess = guessSetup([UMIK2], library(FILE_A), { umik2: 'umik-a' })
    expect(guess.savedMic).toBeNull()
    expect(guess.askWhichMic).toBe(false)
    expect(guess.missingFile).toBe(true)
  })

  it('uses a remembered file that names no model', () => {
    const bySerial = saved('file', '7012345 90deg', '7012345')
    expect(guessSetup([UMIK1], library(bySerial), { umik1: 'file' }).savedMic?.id).toBe('file')
    expect(guessSetup([UMIK1], library(bySerial), {}).savedMic).toBeNull()
  })

  it('asks which mic sits on an interface', () => {
    const files = library(FILE_XLR, FILE_A)
    expect(guessSetup([MACBOOK, SCARLETT], files, {}).askWhichMic).toBe(true)
    const remembered = guessSetup([SCARLETT], files, { scarlett: 'ecm' })
    expect(remembered.savedMic?.id).toBe('ecm')
    expect(remembered.askWhichMic).toBe(false)
    expect(guessSetup([SCARLETT], library(), {}).askWhichMic).toBe(false)
  })

  it('never puts a calibration file on the built-in mic', () => {
    const guess = guessSetup([AIRPODS, MACBOOK], library(FILE_A), { builtin: 'umik-a' })
    expect(guess.input?.uid).toBe('builtin')
    expect(guess.kind).toBe('builtIn')
    expect(guess.savedMic).toBeNull()
    expect(guess.askWhichMic).toBe(false)
  })

  it('breaks ties with the system default, then list order', () => {
    const first = device({ uid: 'one', name: 'Interface One', inputChannels: 4 })
    const second = device({ uid: 'two', name: 'Interface Two', inputChannels: 4, isDefault: true })
    expect(guessSetup([first, second], library(), {}).input?.uid).toBe('two')
    expect(guessSetup([first, { ...second, isDefault: false }], library(), {}).input?.uid).toBe(
      'one',
    )
  })
})

describe('calibrationFileFor', () => {
  it('gives the default file to an audio interface', () => {
    expect(calibrationFileFor(SCARLETT, library(FILE_XLR), {})?.id).toBe('ecm')
  })

  it('gives no interface the default file of a USB mic', () => {
    expect(calibrationFileFor(SCARLETT, library(FILE_A), {})).toBeNull()
  })

  it('gives a USB mic the default file only when it is for that mic', () => {
    expect(calibrationFileFor(UMIK1, library(FILE_B, FILE_A), {})?.id).toBe('umik-b')
    expect(calibrationFileFor(UMIK1, library(FILE_XLR), {})).toBeNull()
    expect(calibrationFileFor(UMIK2, library(FILE_A), {})).toBeNull()
  })

  it('gives other mics only a file that was used with them', () => {
    expect(calibrationFileFor(MACBOOK, library(FILE_XLR), {})).toBeNull()
    expect(calibrationFileFor(YETI, library(FILE_XLR), {})).toBeNull()
    expect(calibrationFileFor(YETI, library(FILE_XLR), { yeti: 'ecm' })?.id).toBe('ecm')
  })

  it('never gives a wired mic the file of a phone', () => {
    const phone = { ...saved('phone', 'Pixel 9', ''), calibrationText: `${PHONE_FILE_HEADER}\n` }
    expect(calibrationFileFor(SCARLETT, library(phone), {})).toBeNull()
  })
})

describe('per-device mic memory', () => {
  beforeEach(() => localStorage.clear())

  it('remembers and forgets a choice', () => {
    rememberMicForDevice('scarlett', 'ecm')
    expect(loadMicByDevice()).toEqual({ scarlett: 'ecm' })
    expect(guessSetup([SCARLETT], library(FILE_XLR, FILE_A)).savedMic?.id).toBe('ecm')
    rememberMicForDevice('scarlett', null)
    expect(loadMicByDevice()).toEqual({})
  })

  it('reads a corrupt store as no memory', () => {
    localStorage.setItem(MIC_BY_DEVICE_KEY, '{not json')
    expect(loadMicByDevice()).toEqual({})
    localStorage.setItem(MIC_BY_DEVICE_KEY, JSON.stringify({ scarlett: 5, other: 'x' }))
    expect(loadMicByDevice()).toEqual({ other: 'x' })
  })
})
