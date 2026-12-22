import { describe, expect, it } from 'vitest'
import {
  answerTrial,
  blindResult,
  blindRounds,
  compareGrid,
  createBlindTest,
  previewSettings,
  revealText,
  sideFor,
  type BlindTrial,
} from './listen'
import type { SurveyRoomDesign } from '@/lib/survey/types'

const design = {
  preampDb: -3.5,
  bands: [
    { hz: 60, gainDb: 3, q: 1.2, kind: 'lowShelf', channel: 'left' },
    { hz: 200, gainDb: -2, q: 2 },
    { hz: 3000, gainDb: 1, q: 1, kind: 'notAFilterKind', channel: 'right' },
  ],
} as unknown as SurveyRoomDesign

describe('previewSettings', () => {
  it('maps bands, channels and the preamp 1:1', () => {
    const settings = previewSettings(design)
    expect(settings).toMatchObject({ enabled: true, source: 'room', preampDb: -3.5 })
    expect(settings.bands).toEqual([
      {
        enabled: true,
        kind: 'lowShelf',
        frequencyHz: 60,
        gainDb: 3,
        q: 1.2,
        channel: 'left',
      },
      {
        enabled: true,
        kind: 'peaking',
        frequencyHz: 200,
        gainDb: -2,
        q: 2,
        channel: 'both',
      },
      {
        enabled: true,
        kind: 'peaking',
        frequencyHz: 3000,
        gainDb: 1,
        q: 1,
        channel: 'right',
      },
    ])
  })
})

describe('compareGrid', () => {
  it('matches the loudness of what plays, the level trim included', () => {
    expect(
      compareGrid({
        measured: [
          { hz: 100, db: 6 },
          { hz: 200, db: -2 },
        ],
        // −3 dB of trim on both, and a bell at 100 Hz.
        correction: [
          { hz: 100, db: -8 },
          { hz: 200, db: -3 },
        ],
      }),
    ).toEqual({ frequenciesHz: [100, 200], beforeDb: [6, -2], afterDb: [-2, -5] })
  })
})

describe('blind test', () => {
  it('creates 5 trials from a seeded random', () => {
    const sequence = [0.2, 0.7, 0.5, 0.9, 0.1]
    let call = 0
    const random = () => sequence[call++]
    const test = createBlindTest(undefined, random)
    expect(test).toHaveLength(5)
    expect(test.map((trial) => trial.id)).toEqual(['t1', 't2', 't3', 't4', 't5'])
    expect(test.map((trial) => trial.x)).toEqual(['a', 'b', 'b', 'b', 'a'])
    expect(test.every((trial) => trial.answer === null)).toBe(true)
  })

  it('answers a trial without mutating the test', () => {
    const test = createBlindTest(2, () => 0.9)
    const answered = answerTrial(test, 't2', 'y')
    expect(answered).not.toBe(test)
    expect(test[1].answer).toBeNull()
    expect(answered[1]).toEqual({ id: 't2', x: 'b', answer: 'y' })
    expect(answered[0]).toBe(test[0])
  })

  it('resolves hidden labels to sides', () => {
    const trial: BlindTrial = { id: 't1', x: 'b', answer: null }
    expect(sideFor(trial, 'x')).toBe('b')
    expect(sideFor(trial, 'y')).toBe('a')
  })

  it('counts preferred-corrected from either hidden label', () => {
    const test: BlindTrial[] = [
      { id: 't1', x: 'b', answer: 'x' },
      { id: 't2', x: 'a', answer: 'y' },
      { id: 't3', x: 'a', answer: null },
      { id: 't4', x: 'b', answer: null },
      { id: 't5', x: 'b', answer: null },
    ]
    expect(blindResult(test)).toEqual({
      answered: 2,
      total: 5,
      preferredCorrected: 2,
      done: false,
    })
    const full = answerTrial(answerTrial(answerTrial(test, 't3', 'x'), 't4', 'x'), 't5', 'y')
    expect(blindResult(full)).toMatchObject({
      answered: 5,
      preferredCorrected: 3,
      done: true,
    })
  })

  it('reveals the verdict', () => {
    expect(revealText({ answered: 5, total: 5, preferredCorrected: 4, done: true })).toBe(
      'You preferred After in 4 of 5 rounds',
    )
    expect(revealText({ answered: 3, total: 5, preferredCorrected: 3, done: false })).toBe('')
  })

  it('lists each answered round with what the pick was', () => {
    // Round 1: X is the corrected side and X is picked; round 2: X is the original, Y picked.
    let test: BlindTrial[] = [
      { id: 't1', x: 'b', answer: null },
      { id: 't2', x: 'a', answer: null },
      { id: 't3', x: 'a', answer: null },
    ]
    test = answerTrial(test, 't1', 'x')
    test = answerTrial(test, 't2', 'y')
    expect(blindRounds(test)).toEqual([
      { round: 1, picked: 'X', was: 'After' },
      { round: 2, picked: 'Y', was: 'After' },
    ])
    expect(blindRounds(answerTrial(test, 't3', 'x'))[2]).toEqual({
      round: 3,
      picked: 'X',
      was: 'Before',
    })
  })
})
