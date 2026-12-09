import { useEffect, useState } from 'react'
import { Button } from '@/components/ui/button'
import {
  correctionCompareOffsetDb,
  correctionSetBypass,
  correctionSetCompareOffset,
  getCorrection,
  setCorrection,
} from '@/lib/api'
import {
  answerTrial,
  blindResult,
  compareGrid,
  createBlindTest,
  previewSettings,
  revealText,
  sideFor,
  type BlindPick,
  type BlindTrial,
} from '@/lib/listen'
import type { CorrectionSettings } from '@/types'
import { Hint, Panel, type StepProps } from './shared'

/* ------------------------------------------------------------------ */
/* Listen — level-matched Before/After on whatever is playing          */
/* ------------------------------------------------------------------ */

interface BlindState {
  trials: BlindTrial[]
  index: number
  playedX: boolean
  playedY: boolean
  playing: BlindPick | null
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

export function ListenStep({ state }: StepProps) {
  const room = state.design?.room ?? null
  const [offset, setOffset] = useState<number | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [side, setSide] = useState<'before' | 'after'>('after')
  const [blind, setBlind] = useState<BlindState | null>(null)

  useEffect(() => {
    if (!room) return
    let cancelled = false
    let kept: CorrectionSettings | null = null
    const restore = async () => {
      await correctionSetCompareOffset(null)
      await correctionSetBypass(false)
      if (kept) await setCorrection(kept)
    }
    const setup = async () => {
      try {
        const snapshot = await getCorrection()
        kept = snapshot.settings
        if (cancelled) return void restore().catch(() => {})
        await setCorrection(previewSettings(room))
        if (cancelled) return void restore().catch(() => {})
        const grid = compareGrid(room.measured, room.corrected)
        const value = await correctionCompareOffsetDb(
          grid.frequenciesHz,
          grid.beforeDb,
          grid.afterDb,
        )
        if (cancelled) return void restore().catch(() => {})
        await correctionSetCompareOffset(value)
        if (cancelled) return void restore().catch(() => {})
        setOffset(value)
      } catch (caught) {
        if (!cancelled) setError(errorMessage(caught))
      }
    }
    void setup()
    return () => {
      cancelled = true
      void restore().catch(() => {})
    }
  }, [room])

  const run = (task: Promise<unknown>) => {
    void task.catch((caught: unknown) => setError(errorMessage(caught)))
  }

  const chooseSide = (next: 'before' | 'after') => {
    setSide(next)
    run(correctionSetBypass(next === 'before'))
  }

  const startBlind = () => {
    setBlind({ trials: createBlindTest(), index: 0, playedX: false, playedY: false, playing: null })
  }

  const play = (pick: BlindPick) => {
    if (!blind) return
    const trial = blind.trials[blind.index]
    if (!trial) return
    run(correctionSetBypass(sideFor(trial, pick) === 'a'))
    setBlind({
      ...blind,
      playing: pick,
      playedX: blind.playedX || pick === 'x',
      playedY: blind.playedY || pick === 'y',
    })
  }

  const prefer = (answer: BlindPick) => {
    if (!blind || !blind.playedX || !blind.playedY) return
    const trial = blind.trials[blind.index]
    if (!trial) return
    setBlind({
      trials: answerTrial(blind.trials, trial.id, answer),
      index: blind.index + 1,
      playedX: false,
      playedY: false,
      playing: null,
    })
  }

  const finishBlind = () => {
    setBlind(null)
    setSide('after')
    run(correctionSetBypass(false))
  }

  const trial = blind ? blind.trials[blind.index] : null
  const matched = offset !== null && (
    <p className="mt-2 font-mono text-[11px] text-[var(--nf-color-text-tertiary)]">
      {`Levels matched (${offset > 0 ? '+' : ''}${offset.toFixed(1)} dB)`}
    </p>
  )

  return (
    <Panel title="Listen">
      <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
        Play music you know well. Switch between Before and After; both play at the same loudness.
      </p>
      {error && (
        <p role="alert" className="nf-note mt-3" data-tone="danger">
          {error}
        </p>
      )}
      {blind ? (
        trial ? (
          <div className="mt-3">
            <p className="text-[11px] text-[var(--nf-color-text-secondary)]">
              Trial {blind.index + 1} of {blind.trials.length}
            </p>
            <div className="mt-2 flex flex-wrap items-center gap-2">
              <Button
                variant="secondary"
                size="sm"
                aria-pressed={blind.playing === 'x'}
                onClick={() => play('x')}
              >
                Play X
              </Button>
              <Button
                variant="secondary"
                size="sm"
                aria-pressed={blind.playing === 'y'}
                onClick={() => play('y')}
              >
                Play Y
              </Button>
            </div>
            <div className="mt-2 flex flex-wrap items-center gap-2">
              <Button
                size="sm"
                disabled={!blind.playedX || !blind.playedY}
                onClick={() => prefer('x')}
              >
                I prefer X
              </Button>
              <Button
                size="sm"
                disabled={!blind.playedX || !blind.playedY}
                onClick={() => prefer('y')}
              >
                I prefer Y
              </Button>
            </div>
            {matched}
          </div>
        ) : (
          <div className="mt-3">
            <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-primary)]">
              {revealText(blindResult(blind.trials))}
            </p>
            <Button size="sm" className="mt-2" onClick={finishBlind}>
              Done
            </Button>
          </div>
        )
      ) : (
        <div className="mt-3">
          <div className="nf-segmented" role="group" aria-label="Compare">
            <button
              type="button"
              className="nf-segment"
              aria-pressed={side === 'before'}
              disabled={!room}
              onClick={() => chooseSide('before')}
            >
              Before
            </button>
            <button
              type="button"
              className="nf-segment"
              aria-pressed={side === 'after'}
              disabled={!room}
              onClick={() => chooseSide('after')}
            >
              After
            </button>
          </div>
          {matched}
          <Button
            variant="secondary"
            size="sm"
            className="mt-2"
            disabled={!room}
            onClick={startBlind}
          >
            Try a blind test
          </Button>
        </div>
      )}
      {!room && (
        <p className="mt-2 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]">
          Design the correction in the strength step first.
        </p>
      )}
      <Hint>Nothing is saved until you apply.</Hint>
    </Panel>
  )
}
