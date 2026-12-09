import type { CorrectionSettings, FilterKind, ResponsePoint } from '@/types'
import type { SurveyRoomDesign } from '@/lib/survey/types'

/* ------------------------------------------------------------------ */
/* Listen — level-matched A/B and the optional blind test              */
/* ------------------------------------------------------------------ */

const FILTER_KINDS: readonly FilterKind[] = [
  'peaking',
  'lowShelf',
  'highShelf',
  'lowPass',
  'highPass',
  'notch',
  'bandPass',
  'allPass',
]

function isFilterKind(kind: string | undefined): kind is FilterKind {
  return FILTER_KINDS.includes(kind as FilterKind)
}

/** The correction settings to audition for a designed room, 1:1 with its bands. */
export function previewSettings(design: SurveyRoomDesign): CorrectionSettings {
  return {
    enabled: true,
    source: 'room',
    preampDb: design.preampDb,
    bands: design.bands.map((band) => ({
      enabled: true,
      kind: isFilterKind(band.kind) ? band.kind : 'peaking',
      frequencyHz: band.hz,
      gainDb: band.gainDb,
      q: band.q,
      channel: band.channel ?? 'both',
    })),
  }
}

/** Frequency grid shared by the before and after curves. */
export function compareGrid(
  before: ResponsePoint[],
  after: ResponsePoint[],
): { frequenciesHz: number[]; beforeDb: number[]; afterDb: number[] } {
  const afterByHz = new Map(after.map((point) => [point.hz, point.db]))
  const frequenciesHz: number[] = []
  const beforeDb: number[] = []
  const afterDb: number[] = []
  for (const point of before) {
    const afterDbAtHz = afterByHz.get(point.hz)
    if (afterDbAtHz === undefined) continue
    frequenciesHz.push(point.hz)
    beforeDb.push(point.db)
    afterDb.push(afterDbAtHz)
  }
  return { frequenciesHz, beforeDb, afterDb }
}

/** 'a' is the original (correction bypassed), 'b' is the corrected side. */
export type BlindSide = 'a' | 'b'

/** The hidden X/Y labels shown to the person; Y is always the other side. */
export type BlindPick = 'x' | 'y'

export interface BlindTrial {
  id: string
  x: BlindSide
  answer: BlindPick | null
}

export function createBlindTest(trials = 5, random: () => number = Math.random): BlindTrial[] {
  return Array.from({ length: trials }, (_, index) => ({
    id: `t${index + 1}`,
    x: random() < 0.5 ? 'a' : 'b',
    answer: null,
  }))
}

/** Record the preferred label for one trial; the input test is never mutated. */
export function answerTrial(test: BlindTrial[], id: string, answer: BlindPick): BlindTrial[] {
  return test.map((trial) => (trial.id === id ? { ...trial, answer } : trial))
}

/** Which side a hidden label stands for in this trial. */
export function sideFor(trial: BlindTrial, pick: BlindPick): BlindSide {
  if (pick === 'x') return trial.x
  return trial.x === 'a' ? 'b' : 'a'
}

export interface BlindResult {
  answered: number
  total: number
  preferredCorrected: number
  done: boolean
}

export function blindResult(test: BlindTrial[]): BlindResult {
  let answered = 0
  let preferredCorrected = 0
  for (const trial of test) {
    if (!trial.answer) continue
    answered += 1
    if (sideFor(trial, trial.answer) === 'b') preferredCorrected += 1
  }
  return { answered, total: test.length, preferredCorrected, done: answered === test.length }
}

/** "You preferred After in 4 of 5 rounds" once every round is answered. */
export function revealText(result: BlindResult): string {
  if (!result.done) return ''
  return `You preferred After in ${result.preferredCorrected} of ${result.total} rounds`
}

export interface BlindRound {
  round: number
  picked: 'X' | 'Y'
  /** What the picked label was, revealed after the last round. */
  was: 'After' | 'Before'
}

/** One row per answered round: which label was picked and what it was. */
export function blindRounds(test: BlindTrial[]): BlindRound[] {
  const rounds: BlindRound[] = []
  test.forEach((trial, index) => {
    if (!trial.answer) return
    rounds.push({
      round: index + 1,
      picked: trial.answer === 'x' ? 'X' : 'Y',
      was: sideFor(trial, trial.answer) === 'b' ? 'After' : 'Before',
    })
  })
  return rounds
}
