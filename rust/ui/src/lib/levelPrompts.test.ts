import { describe, expect, it } from 'vitest'
import {
  afterTest,
  levelPrompts,
  micGainKind,
  micSensitivityDb,
  seatSplDb,
} from '@/lib/levelPrompts'
import type { MicLibrary, SavedMic } from '@/lib/micLibrary'
import type { MeasureInputDevice } from '@/lib/measureApi'
import type { LevelReading, SurveyDraft } from '@/lib/survey/types'

function device(patch: Partial<MeasureInputDevice>): MeasureInputDevice {
  return {
    uid: 'mock-input',
    name: 'Input',
    inputChannels: 1,
    outputChannels: 0,
    transport: 'usb',
    nominalSampleRate: 48_000,
    availableSampleRates: [48_000],
    isDefault: false,
    ...patch,
  }
}

const UMIK = device({ uid: 'mock-umik-1', name: 'UMIK-1', isDefault: true })
const VOLT = device({ uid: 'mock-volt-2', name: 'Volt 2', inputChannels: 2 })
const BUILT_IN = device({ uid: 'mock-built-in', name: 'Built-in microphone', transport: 'builtIn' })

function draft(patch: Partial<SurveyDraft['setup']> = {}): Pick<SurveyDraft, 'setup'> {
  return {
    setup: {
      input: 'UMIK-1',
      output: 'Desk speakers',
      inputUid: 'mock-umik-1',
      outputUid: 'mock-out',
      sampleRate: 48_000,
      channelMode: 'stereo',
      timing: 'acoustic',
      timingTested: true,
      timingMessage: '',
      ...patch,
    },
  }
}

function reading(patch: Partial<LevelReading> & { state: LevelReading['state'] }): LevelReading {
  return {
    levelDb: -18.2,
    noiseFloorDb: -64,
    snrDb: 46,
    clipping: 'none',
    driftMs: 0,
    title: 'Room is quiet enough.',
    fix: 'Keep the mic where the seat is.',
    ...patch,
  }
}

function savedMic(patch: Partial<SavedMic> = {}): SavedMic {
  return {
    id: 'mic-1',
    model: 'UMIK-1',
    serial: null,
    orientation: 90,
    sensitivityDb: null,
    range: '20–20000 Hz',
    points: 3,
    fileName: 'umik.txt',
    calibrationText: '20 0\n1000 0\n20000 0\n',
    addedAt: '2026-01-01',
    ...patch,
  }
}

const EMPTY_LIBRARY: MicLibrary = { mics: [], defaultId: null }

describe('micGainKind', () => {
  it('calls a multi-channel interface input adjustable', () => {
    expect(micGainKind(draft({ inputUid: 'mock-volt-2' }), [UMIK, VOLT])).toBe('interface')
  })

  it('treats a USB measurement mic as fixed gain', () => {
    expect(micGainKind(draft(), [UMIK, VOLT])).toBe('fixed')
  })

  it('treats a built-in mic as fixed gain', () => {
    expect(micGainKind(draft({ inputUid: 'mock-built-in' }), [UMIK, BUILT_IN])).toBe('fixed')
  })

  it('treats the paired phone as fixed gain even on an interface name', () => {
    expect(micGainKind(draft({ micSource: 'phone', inputUid: 'mock-volt-2' }), [UMIK, VOLT])).toBe(
      'fixed',
    )
  })

  it('falls back to fixed gain when the input is not loaded', () => {
    expect(micGainKind(draft({ inputUid: 'missing' }), [UMIK, VOLT])).toBe('fixed')
    expect(micGainKind(draft(), [])).toBe('fixed')
  })
})

describe('levelPrompts', () => {
  it('adds the gain prompt for interface mics only', () => {
    expect(levelPrompts('interface')).toEqual(['volume', 'gain', 'test'])
    expect(levelPrompts('fixed')).toEqual(['volume', 'test'])
  })
})

describe('afterTest', () => {
  const good = reading({ state: 'good' })

  it('names one fix per mic kind when the mic clipped', () => {
    expect(afterTest(reading({ state: 'clipping' }), 'interface', null)).toBe('clipInterface')
    expect(afterTest(reading({ state: 'clipping' }), 'fixed', null)).toBe('clipFixed')
    expect(afterTest(reading({ state: 'clipping' }), 'fixed', null, true)).toBe('clipLowered')
    expect(afterTest(reading({ state: 'clipping' }), 'interface', null, true)).toBe('clipInterface')
  })

  it('trusts the clipping count even when the state reads good', () => {
    expect(afterTest(reading({ state: 'good', clipping: '12 samples' }), 'fixed', 74)).toBe(
      'clipFixed',
    )
  })

  it('names one fix per mic kind when the test was too quiet', () => {
    expect(afterTest(reading({ state: 'too-quiet' }), 'interface', null)).toBe('quietInterface')
    expect(afterTest(reading({ state: 'too-quiet' }), 'fixed', null)).toBe('quietFixed')
  })

  it('shows the noisy room card for a noisy reading', () => {
    expect(afterTest(reading({ state: 'noisy' }), 'fixed', 74)).toBe('noisy')
  })

  it('warns over 85 dB SPL only with a known sensitivity', () => {
    expect(afterTest(good, 'fixed', 85)).toBe('good')
    expect(afterTest(good, 'fixed', 85.1)).toBe('loud')
    expect(afterTest(good, 'fixed', 88)).toBe('loud')
    expect(afterTest(good, 'fixed', null)).toBe('good')
  })

  it('lets clipping and noise win over a loud seat', () => {
    expect(afterTest(reading({ state: 'clipping' }), 'interface', 95)).toBe('clipInterface')
    expect(afterTest(reading({ state: 'too-quiet' }), 'fixed', 95)).toBe('quietFixed')
    expect(afterTest(reading({ state: 'noisy' }), 'fixed', 95)).toBe('noisy')
  })

  it('is good when nothing is wrong', () => {
    expect(afterTest(good, 'interface', 74)).toBe('good')
    expect(afterTest(good, 'fixed', 74)).toBe('good')
  })
})

describe('seatSplDb', () => {
  it('is null without a known sensitivity', () => {
    expect(seatSplDb(reading({ state: 'good' }), null)).toBeNull()
    expect(seatSplDb(reading({ state: 'good' }), Number.NaN)).toBeNull()
  })

  it('shifts the measured dBFS by the calibration at 94 dB SPL', () => {
    // -58 dBFS with -38 dBFS at 94 dB SPL is 74 dB SPL at the seat.
    expect(seatSplDb(reading({ state: 'good', levelDb: -58 }), -38)).toBe(74)
    expect(seatSplDb(reading({ state: 'good', levelDb: -18.2 }), -38)).toBeCloseTo(113.8)
  })
})

describe('micSensitivityDb', () => {
  const importedDraft = {
    micId: 'imported',
    importedMic: {
      fileName: 'umik.txt',
      model: 'UMIK-1',
      serial: null,
      orientation: 90 as const,
      pointCount: 3,
      minHz: 20,
      maxHz: 20_000,
    },
  }

  it('is null without an active calibration file', () => {
    expect(micSensitivityDb({ micId: 'native', importedMic: null }, EMPTY_LIBRARY)).toBeNull()
    expect(micSensitivityDb({ micId: 'imported', importedMic: null }, EMPTY_LIBRARY)).toBeNull()
  })

  it('is null when the file is not in the library', () => {
    expect(micSensitivityDb(importedDraft, EMPTY_LIBRARY)).toBeNull()
  })

  it('reads the sensitivity saved with the library entry', () => {
    const library: MicLibrary = {
      mics: [savedMic({ sensitivityDb: -38 })],
      defaultId: 'mic-1',
    }
    expect(micSensitivityDb(importedDraft, library)).toBe(-38)
  })

  it('takes the sensitivity of the file in use when two have the same name', () => {
    const library: MicLibrary = {
      mics: [
        savedMic({ calibrationText: '# Sensitivity: -52.0 dB\n20 0\n1000 0\n' }),
        savedMic({ id: 'mic-2', calibrationText: '# Sensitivity: -38.0 dB\n20 0\n1000 0\n' }),
      ],
      defaultId: 'mic-1',
    }
    const calibrationText = library.mics[1].calibrationText
    const draft = {
      ...importedDraft,
      importedMic: { ...importedDraft.importedMic, calibrationText },
    }
    expect(micSensitivityDb(draft, library)).toBe(-38)
  })

  it('parses the saved file text when the entry kept no sensitivity', () => {
    const library: MicLibrary = {
      mics: [savedMic({ calibrationText: '# Sensitivity: -38.0 dB\n20 0\n1000 0\n20000 0\n' })],
      defaultId: 'mic-1',
    }
    expect(micSensitivityDb(importedDraft, library)).toBe(-38)
  })

  it('is null when neither the entry nor the file carries a sensitivity', () => {
    expect(micSensitivityDb(importedDraft, { mics: [savedMic()], defaultId: 'mic-1' })).toBeNull()
  })
})
