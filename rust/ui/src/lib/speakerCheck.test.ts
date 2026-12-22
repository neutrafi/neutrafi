import { describe, expect, it } from 'vitest'
import { silentTitle, speakerCheck, speakerPhase, type SpeakerTracking } from './speakerCheck'

function tracking(overrides: Partial<SpeakerTracking> = {}): SpeakerTracking {
  return {
    running: true,
    held: [false, false],
    grille: null,
    grilleFailed: false,
    ...overrides,
  }
}

describe('speakerPhase', () => {
  it('is manual without live locating', () => {
    expect(speakerPhase(null)).toBe('manual')
    expect(speakerPhase(tracking({ running: false }))).toBe('manual')
    expect(speakerPhase(tracking({ running: false, starting: true }))).toBe('starting')
  })

  it('starts at the left speaker', () => {
    expect(speakerPhase(tracking())).toBe('left')
  })

  it('moves to the right speaker once the left hold is in', () => {
    expect(speakerPhase(tracking({ held: [true, false] }))).toBe('leftFound')
    expect(speakerPhase(tracking({ held: [false, true] }))).toBe('left')
  })

  it('is bothFound when the grille arrives unswapped', () => {
    expect(
      speakerPhase(tracking({ held: [true, true], grille: { spacingM: 2, swapped: false } })),
    ).toBe('bothFound')
  })

  it('is swapped when the grille says left and right are reversed', () => {
    expect(
      speakerPhase(tracking({ held: [true, true], grille: { spacingM: 2, swapped: true } })),
    ).toBe('swapped')
  })

  it('is failed when the grille holds heard no usable clicks', () => {
    expect(speakerPhase(tracking({ grilleFailed: true }))).toBe('failed')
    expect(
      speakerPhase(tracking({ grilleFailed: true, grille: { spacingM: 2, swapped: false } })),
    ).toBe('failed')
  })
})

describe('silentTitle', () => {
  it('blames the side whose hold did not complete', () => {
    expect(silentTitle([true, false])).toBe('No sound from the right speaker')
    expect(silentTitle([false, true])).toBe('No sound from the left speaker')
    expect(silentTitle([false, false])).toBe('No clicks heard')
    expect(silentTitle([true, true])).toBe('No clicks heard')
  })
})

describe('speakerCheck', () => {
  it('lets the survey go on after a clean grille or without locating', () => {
    expect(speakerCheck('bothFound')).toBe('found')
    expect(speakerCheck('failed')).toBe('skipped')
    expect(speakerCheck('manual')).toBe('skipped')
    expect(speakerCheck('left')).toBe('pending')
    expect(speakerCheck('leftFound')).toBe('pending')
    expect(speakerCheck('swapped')).toBe('pending')
    expect(speakerCheck('starting')).toBeNull()
  })
})
