import { describe, expect, it } from 'vitest'
import {
  TARGET_PRESETS,
  presetById,
  roomTargetValues,
  targetResponseDb,
  targetResponsePoints,
} from './target'

describe('Preference target', () => {
  it('is exactly 0 dB at 1 kHz', () => {
    expect(targetResponseDb(1000, presetById('preference').values)).toBeCloseTo(0, 5)
    expect(targetResponseDb(1000, presetById('bass-forward').values)).toBeCloseTo(0, 5)
  })

  it('lifts the bass and tilts the treble for the default Preference preset', () => {
    const values = presetById('preference').values
    expect(targetResponseDb(50, values)).toBeGreaterThan(3)
    expect(targetResponseDb(20000, values)).toBeLessThan(-3)
    expect(targetResponseDb(3000, values)).toBeGreaterThan(
      targetResponseDb(3000, { ...values, earGainDb: 0 }),
    )
  })

  it('keeps the default 20 Hz response at the bass-shelf level', () => {
    const value = targetResponseDb(20, presetById('preference').values)
    expect(value).toBeGreaterThan(5.5)
    expect(value).toBeLessThan(6.5)
  })

  it('does not apply the tilt below 1 kHz', () => {
    const values = presetById('preference').values
    const withoutTilt = { ...values, tiltDb: 0 }
    for (const hz of [20, 50, 100, 200, 400]) {
      expect(
        Math.abs(targetResponseDb(hz, values) - targetResponseDb(hz, withoutTilt)),
      ).toBeLessThan(0.3)
    }
  })

  it('is flat for the Flat preset', () => {
    const values = presetById('flat').values
    for (const hz of [20, 50, 100, 1000, 10000, 20000]) {
      expect(Math.abs(targetResponseDb(hz, values))).toBeLessThan(0.01)
    }
  })

  it('produces a sorted log-spaced point list', () => {
    const points = targetResponsePoints()
    expect(points.length).toBeGreaterThan(20)
    expect(points[0].hz).toBe(20)
    expect(points[points.length - 1].hz).toBe(20000)
    for (let index = 1; index < points.length; index += 1) {
      expect(points[index].hz).toBeGreaterThan(points[index - 1].hz)
    }
  })

  it('ships four original presets with Preference first', () => {
    expect(TARGET_PRESETS.map((preset) => preset.name)).toEqual([
      'Preference',
      'Flat',
      'Gentle tilt',
      'Bass-forward',
    ])
  })
})

describe('roomTargetValues', () => {
  it('keeps the sliders and drops the ear-gain bell', () => {
    const values = presetById('preference').values
    const room = roomTargetValues(values)
    expect(room.bassDb).toBe(values.bassDb)
    expect(room.tiltDb).toBe(values.tiltDb)
    expect(room.trebleDb).toBe(values.trebleDb)
    expect(room.earGainDb).toBe(0)
  })

  it('sits more than 2 dB below the headphone target at 3 kHz', () => {
    const values = presetById('preference').values
    expect(
      targetResponseDb(3000, values) - targetResponseDb(3000, roomTargetValues(values)),
    ).toBeGreaterThan(2)
  })
})

describe('target curve against Rust', () => {
  // Printed by `nf_target::sample_with_shape` (rust/crates/nf-target/src/response.rs),
  // which computes the target you hear. Run it again when its shelves change.
  const HZ = [20, 40, 61, 100, 200, 500, 1000, 2000, 3000, 5000, 8000, 10000]
  it.each([
    [
      'bass',
      { bassDb: 12, tiltDb: 0, trebleDb: 0, earGainDb: 0 },
      [11.98, 11.67, 10.5, 6.5, 1.06, 0.03, 0, 0, 0, 0, 0, 0],
    ],
    [
      'tilt',
      { bassDb: 0, tiltDb: -6, trebleDb: 0, earGainDb: 0 },
      [0, 0, 0, 0, 0, 0, 0, -1.76, -4.23, -5.53, -5.83, -5.9],
    ],
    [
      'treble',
      { bassDb: 0, tiltDb: 0, trebleDb: 3, earGainDb: 0 },
      [0, 0, 0, 0, 0, 0, 0, 0, 0.02, 0.18, 0.88, 1.5],
    ],
    [
      'Preference',
      { bassDb: 6, tiltDb: -6, trebleDb: 0, earGainDb: 4 },
      [5.99, 5.87, 5.35, 3.28, 0.45, 0.01, 0, 0.18, -0.83, -4.06, -5.66, -6.02],
    ],
  ])('draws the %s curve that Rust plays', (_name, values, expected) => {
    HZ.forEach((hz, index) => {
      const error = Math.abs(targetResponseDb(hz, values) - expected[index])
      expect(error, `${hz} Hz`).toBeLessThan(0.15)
    })
  })
})
