/**
 * Original Neutrafi "Preference" target curve.
 *
 * Coefficients (the licence policy §A.7):
 *   Bass   low shelf  105 Hz  Q 0.70  default +6 dB
 *   Tilt   1 kHz-anchored high shelf, default −6 dB at 20 kHz; the stage is
 *          faded in above 1 kHz so it never lifts the bass shelf
 *   Treble high shelf  10 kHz Q 0.70  default 0 dB
 *   Ear gain bell 3 kHz Q 0.90 fixed +4 dB for the Preference preset; the
 *          bell rolls off below 1 kHz so its skirt does not offset the bass
 *
 * The curve is normalised to 0 dB at 1 kHz. With the default Preference
 * values the 20 Hz response is therefore the +6 dB bass shelf alone, not the
 * ~+11.4 dB produced when the tilt is applied full-band. No published curve
 * points are used.
 */

import type { TargetParams, TargetShape } from '../types'

export type TargetPresetId = 'preference' | 'flat' | 'gentle-tilt' | 'bass-forward'

export interface TargetValues {
  bassDb: number
  tiltDb: number
  trebleDb: number
  earGainDb: number
}

export interface TargetPreset {
  id: TargetPresetId
  name: string
  description: string
  values: TargetValues
}

export const TARGET_PRESETS: ReadonlyArray<TargetPreset> = [
  {
    id: 'preference',
    name: 'Preference',
    description: 'Smooth bass, gentle tilt and a little air. The default.',
    values: { bassDb: 6, tiltDb: -6, trebleDb: 0, earGainDb: 4 },
  },
  {
    id: 'flat',
    name: 'Flat',
    description: 'No shelf lift, no tilt. A neutral reference.',
    values: { bassDb: 0, tiltDb: 0, trebleDb: 0, earGainDb: 0 },
  },
  {
    id: 'gentle-tilt',
    name: 'Gentle tilt',
    description: 'Half the preference tilt above 1 kHz, with a light bass lift.',
    values: { bassDb: 3, tiltDb: -3, trebleDb: 0, earGainDb: 2 },
  },
  {
    id: 'bass-forward',
    name: 'Bass-forward',
    description: 'More low-end weight for quieter listening.',
    values: { bassDb: 9, tiltDb: -4, trebleDb: 1, earGainDb: 4 },
  },
]

export const DEFAULT_TARGET_VALUES: TargetValues = { ...TARGET_PRESETS[0].values }

export const TARGET_FREQUENCIES = [
  20, 25, 31.5, 40, 50, 63, 80, 100, 125, 160, 200, 250, 315, 400, 500, 630, 800, 1000, 1250, 1600,
  2000, 2500, 3150, 4000, 5000, 6300, 8000, 10000, 12500, 16000, 20000,
]

export function targetParams(values: TargetValues): TargetParams {
  return {
    bassDb: values.bassDb,
    tiltDbAt20k: values.tiltDb,
    trebleDb: values.trebleDb,
  }
}

export function targetShape(values: TargetValues): TargetShape {
  return { earGainDb: values.earGainDb }
}

interface Biquad {
  b0: number
  b1: number
  b2: number
  a0: number
  a1: number
  a2: number
}

function lowShelf(sampleRate: number, shelfHz: number, gainDb: number, q: number): Biquad {
  const a = 10 ** (gainDb / 40)
  const w0 = (2 * Math.PI * shelfHz) / sampleRate
  const cos = Math.cos(w0)
  const alpha = (Math.sin(w0) / (2 * q)) * Math.sqrt(2)
  const twoRootAAlpha = 2 * Math.sqrt(a) * alpha
  const b0 = a * (a + 1 - (a - 1) * cos + twoRootAAlpha)
  const b1 = 2 * a * (a - 1 - (a + 1) * cos)
  const b2 = a * (a + 1 - (a - 1) * cos - twoRootAAlpha)
  const a0 = a + 1 + (a - 1) * cos + twoRootAAlpha
  const a1 = -2 * (a - 1 + (a + 1) * cos)
  const a2 = a + 1 + (a - 1) * cos - twoRootAAlpha
  return { b0, b1, b2, a0, a1, a2 }
}

function highShelf(sampleRate: number, shelfHz: number, gainDb: number, q: number): Biquad {
  const a = 10 ** (gainDb / 40)
  const w0 = (2 * Math.PI * shelfHz) / sampleRate
  const cos = Math.cos(w0)
  const alpha = (Math.sin(w0) / (2 * q)) * Math.sqrt(2)
  const twoRootAAlpha = 2 * Math.sqrt(a) * alpha
  const b0 = a * (a + 1 + (a - 1) * cos + twoRootAAlpha)
  const b1 = -2 * a * (a - 1 + (a + 1) * cos)
  const b2 = a * (a + 1 + (a - 1) * cos - twoRootAAlpha)
  const a0 = a + 1 - (a - 1) * cos + twoRootAAlpha
  const a1 = 2 * (a - 1 - (a + 1) * cos)
  const a2 = a + 1 - (a - 1) * cos - twoRootAAlpha
  return { b0, b1, b2, a0, a1, a2 }
}

function peaking(sampleRate: number, bandHz: number, gainDb: number, q: number): Biquad {
  const a = 10 ** (gainDb / 40)
  const w0 = (2 * Math.PI * bandHz) / sampleRate
  const cos = Math.cos(w0)
  const alpha = Math.sin(w0) / (2 * q)
  return {
    b0: 1 + alpha * a,
    b1: -2 * cos,
    b2: 1 - alpha * a,
    a0: 1 + alpha / a,
    a1: -2 * cos,
    a2: 1 - alpha / a,
  }
}

function magnitudeDb(biquad: Biquad, frequencyHz: number, sampleRate: number): number {
  const w = (2 * Math.PI * frequencyHz) / sampleRate
  const cos1 = Math.cos(w)
  const cos2 = Math.cos(2 * w)
  const sin1 = Math.sin(w)
  const sin2 = Math.sin(2 * w)
  const numeratorReal = biquad.b0 + biquad.b1 * cos1 + biquad.b2 * cos2
  const numeratorImag = -(biquad.b1 * sin1 + biquad.b2 * sin2)
  const denominatorReal = biquad.a0 + biquad.a1 * cos1 + biquad.a2 * cos2
  const denominatorImag = -(biquad.a1 * sin1 + biquad.a2 * sin2)
  const numerator = Math.hypot(numeratorReal, numeratorImag)
  const denominator = Math.hypot(denominatorReal, denominatorImag) || 1
  const ratio = numerator / denominator || 1
  return 20 * Math.log10(ratio)
}

// Keep these in sync with `nf-target`: the tilt is faded in over 1–4 kHz and
// the ear-gain bell rolls off over 500 Hz–1 kHz, both with a smoothstep in log
// frequency so the curve has no kink at either edge.
const TILT_GATE_START_HZ = 1000
const TILT_GATE_END_HZ = 4000
const EAR_GAIN_GATE_START_HZ = 500
const EAR_GAIN_GATE_END_HZ = 1000

function smoothGate(frequencyHz: number, startHz: number, endHz: number): number {
  if (frequencyHz <= startHz) return 0
  if (frequencyHz >= endHz) return 1
  const position = Math.log(frequencyHz / startHz) / Math.log(endHz / startHz)
  return position * position * (3 - 2 * position)
}

function rawTarget(frequencyHz: number, values: TargetValues): number {
  const sampleRate = 48000
  let db = 0
  if (values.bassDb) {
    db += magnitudeDb(lowShelf(sampleRate, 105, values.bassDb, 0.7), frequencyHz, sampleRate)
  }
  if (values.tiltDb) {
    const shelf = highShelf(sampleRate, 1000, values.tiltDb, 0.5)
    const shelfAtFrequency = magnitudeDb(shelf, frequencyHz, sampleRate)
    const shelfAtOneK = magnitudeDb(shelf, 1000, sampleRate)
    const shelfAtTwentyK = magnitudeDb(shelf, 20000, sampleRate)
    const span = shelfAtTwentyK - shelfAtOneK
    const tiltAtFrequency =
      Math.abs(span) < 1e-6 ? 0 : ((shelfAtFrequency - shelfAtOneK) / span) * values.tiltDb
    db += smoothGate(frequencyHz, TILT_GATE_START_HZ, TILT_GATE_END_HZ) * tiltAtFrequency
  }
  if (values.trebleDb) {
    db += magnitudeDb(highShelf(sampleRate, 10000, values.trebleDb, 0.7), frequencyHz, sampleRate)
  }
  if (values.earGainDb) {
    const bell = peaking(sampleRate, 3000, values.earGainDb, 0.9)
    const earAtFrequency = magnitudeDb(bell, frequencyHz, sampleRate)
    const earAtOneK = magnitudeDb(bell, 1000, sampleRate)
    db +=
      smoothGate(frequencyHz, EAR_GAIN_GATE_START_HZ, EAR_GAIN_GATE_END_HZ) *
      (earAtFrequency - earAtOneK)
  }
  return db
}

/** Target response in dB relative to 1 kHz (exactly 0 dB at 1 kHz). */
export function targetResponseDb(frequencyHz: number, values: TargetValues): number {
  const hz = Math.max(1, frequencyHz)
  return rawTarget(hz, values) - rawTarget(1000, values)
}

export interface TargetPoint {
  hz: number
  db: number
}

export function targetResponsePoints(values: TargetValues = DEFAULT_TARGET_VALUES): TargetPoint[] {
  return TARGET_FREQUENCIES.map((hz) => ({ hz, db: targetResponseDb(hz, values) }))
}

/** Room targets never carry the headphone ear-gain bell. */
export function roomTargetValues(values: TargetValues): TargetValues {
  return { ...values, earGainDb: 0 }
}

export function presetById(id: TargetPresetId): TargetPreset {
  return TARGET_PRESETS.find((preset) => preset.id === id) ?? TARGET_PRESETS[0]
}

export function formatTargetDb(value: number, digits = 1): string {
  const rounded = Math.round(value * 10 ** digits) / 10 ** digits
  return `${rounded < 0 ? '−' : rounded > 0 ? '+' : ''}${Math.abs(rounded).toFixed(digits)}`
}
