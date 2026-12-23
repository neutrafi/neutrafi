import { useEffect, useState } from 'react'
import { Button } from '@/components/ui/button'
import {
  correctionCompareOffsetDb,
  correctionSetBypass,
  correctionSetCompareOffset,
  correctionSetPreview,
} from '@/lib/api'
import { Check } from 'lucide-react'
import { filterRows } from '@/lib/filterSummary'
import {
  answerTrial,
  blindResult,
  blindRounds,
  compareGrid,
  createBlindTest,
  previewSettings,
  revealText,
  sideFor,
  type BlindPick,
  type BlindTrial,
} from '@/lib/listen'
import { formatTargetDb } from '@/lib/target'
import {
  buildRoomTarget,
  comparePreset,
  isPersonalised,
  roomCardGroups,
  roomPresetName,
  sameRoomTarget,
} from '@/lib/roomTargets'
import { useRoomTargetCatalog } from '@/components/target/useRoomTargetCatalog'
import { useOutputView } from '@/hooks/useOutputView'
import { measuredOutput } from '@/lib/survey'
import { listenRemoteView, remoteFollows, type RemoteViewSpec } from '@/lib/remoteView'
import { usePublishRemoteView, useRemoteActions } from '@/hooks/useRemoteView'
import type { RoomTarget } from '@/types'
import { NotHeardNotice } from '@/components/NotHeardNotice'
import { Hint, KV, Panel, type StepProps } from './shared'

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

/** Before and After differ by the correction alone: the EQ stays on both. */
const playBefore = (before: boolean) => correctionSetBypass(before, true)

export function ListenStep({ state, engine }: StepProps) {
  const room = state.design?.room ?? null
  const [offset, setOffset] = useState<number | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [side, setSide] = useState<'before' | 'after'>('after')
  const [blind, setBlind] = useState<BlindState | null>(null)
  const { catalog } = useRoomTargetCatalog()
  // The target from the Target step stays on offer after switching to the other one.
  const [chosen] = useState(state.draft.roomTarget)
  const cardName = (preset: RoomTarget['preset']) =>
    catalog?.find((card) => card.id === preset)?.name ?? roomPresetName(preset)
  const otherPreset = catalog
    ? comparePreset(
        roomCardGroups(catalog, true).flatMap((group) => group.cards),
        chosen,
        state.draft.compareTarget,
      )
    : null
  const targetChoices: Array<{ label: string; target: RoomTarget }> = otherPreset
    ? [
        {
          label: chosen.custom
            ? 'Custom'
            : isPersonalised(chosen)
              ? 'Your target'
              : cardName(chosen.preset),
          target: chosen,
        },
        { label: cardName(otherPreset), target: buildRoomTarget(otherPreset) },
      ]
    : []
  const redesigning = state.busy === 'design'

  // The preview is heard on the output that plays, and ends when another one does.
  const { outputs, playing, listen } = useOutputView()
  const measured = measuredOutput(state.draft)
  const playingId = playing?.id ?? null
  const elsewhere = measured !== null && playingId !== null && playingId !== measured
  const measuredName = outputs.find(({ id }) => id === measured)?.name ?? state.draft.setup.output
  const canPlay = room !== null && !elsewhere
  const [heardOn, setHeardOn] = useState(playingId)
  if (heardOn !== playingId) {
    setHeardOn(playingId)
    // The first read of the outputs is no change.
    if (heardOn !== null) {
      setSide('after')
      setOffset(null)
      if (blind && blind.index < blind.trials.length) {
        setError('The blind test ended because another output plays now.')
        setBlind(null)
      }
    }
  }

  useEffect(() => {
    if (!room || elsewhere) return
    let cancelled = false
    const setup = async () => {
      try {
        await correctionSetPreview(previewSettings(room))
        if (cancelled) return
        // The step opens on After, also when a bypass was still held.
        await playBefore(false)
        if (cancelled) return
        const grid = compareGrid(room)
        const value = await correctionCompareOffsetDb(
          grid.frequenciesHz,
          grid.beforeDb,
          grid.afterDb,
        )
        if (cancelled) return
        await correctionSetCompareOffset(value)
        if (!cancelled) setOffset(value)
      } catch (caught) {
        if (!cancelled) setError(errorMessage(caught))
      }
    }
    void setup()
    return () => {
      cancelled = true
    }
  }, [room, elsewhere, playingId])

  // Leaving the step ends the preview. Sent at once and not per design, so it
  // can never land after the next preview and silence it.
  useEffect(
    () => () => {
      void Promise.all([
        correctionSetCompareOffset(null),
        playBefore(false),
        correctionSetPreview(null),
      ]).catch(() => {})
    },
    [],
  )

  const run = (task: Promise<unknown>) => {
    void task.catch((caught: unknown) => setError(errorMessage(caught)))
  }

  const chooseSide = (next: 'before' | 'after') => {
    setSide(next)
    run(playBefore(next === 'before'))
  }

  // A new target redesigns from the same measurement; the preview reloads with the design.
  const switchTarget = (next: RoomTarget) => {
    if (state.busy !== null || sameRoomTarget(next, state.draft.roomTarget)) return
    setSide('after')
    engine.setRoomTarget(next)
    void engine.designCorrection()
  }

  const startBlind = () => {
    const trials = createBlindTest()
    const first = trials[0]
    // Each round opens on X, so the segment always shows what is playing.
    if (first) run(playBefore(sideFor(first, 'x') === 'a'))
    setBlind({ trials, index: 0, playedX: true, playedY: false, playing: 'x' })
  }

  const play = (pick: BlindPick) => {
    if (!blind) return
    const trial = blind.trials[blind.index]
    if (!trial) return
    run(playBefore(sideFor(trial, pick) === 'a'))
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
    const trials = answerTrial(blind.trials, trial.id, answer)
    const next = trials[blind.index + 1]
    if (next) run(playBefore(sideFor(next, 'x') === 'a'))
    setBlind({
      trials,
      index: blind.index + 1,
      playedX: Boolean(next),
      playedY: false,
      playing: next ? 'x' : null,
    })
  }

  const finishBlind = () => {
    setBlind(null)
    setSide('after')
    run(playBefore(false))
  }

  // The footer's Apply waits for the blind test; primitives keep this from looping.
  const blindActive = blind !== null
  const blindTotal = blind?.trials.length ?? 0
  const blindDone = blindActive && blind.index >= blindTotal
  const blindRound = blind ? Math.min(blind.index + 1, blindTotal) : 0
  useEffect(() => {
    engine.setBlindTest(
      blindActive ? { round: blindRound, rounds: blindTotal, done: blindDone } : null,
    )
  }, [engine, blindActive, blindRound, blindTotal, blindDone])
  useEffect(() => () => engine.setBlindTest(null), [engine])

  const trial = blind ? blind.trials[blind.index] : null

  // The paired phone shows the same compare or blind round.
  const remoteOn = remoteFollows(state)
  const remoteView: RemoteViewSpec = listenRemoteView({
    side,
    offsetDb: offset,
    trial:
      blind && trial
        ? {
            trialId: trial.id,
            trial: blind.index + 1,
            trials: blind.trials.length,
            playing: blind.playing === 'y' ? 'y' : 'x',
            heardBoth: blind.playedX && blind.playedY,
          }
        : null,
    blindActive: blind !== null,
    blindBody: blind ? revealText(blindResult(blind.trials)) : undefined,
    hasRoom: Boolean(room),
  })
  usePublishRemoteView(remoteView, remoteOn)
  useRemoteActions((notice) => {
    const value = (notice.value ?? {}) as Record<string, unknown>
    if (notice.action === 'ab_select' && (value.side === 'a' || value.side === 'b')) {
      if (blind && trial) play(value.side === 'a' ? 'x' : 'y')
      else if (!blind && canPlay) chooseSide(value.side === 'a' ? 'before' : 'after')
    } else if (notice.action === 'blind_answer') {
      if (trial && value.trialId === trial.id && (value.answer === 'x' || value.answer === 'y')) {
        prefer(value.answer)
      }
    } else if (notice.action === 'apply' && room && !(blind && trial) && state.busy === null) {
      engine.next()
    }
  }, remoteOn)
  const matched = offset !== null && (
    <p className="nf-note mt-3" data-tone="live">
      <Check aria-hidden="true" />
      {`Levels matched (${formatTargetDb(offset)} dB)`}
    </p>
  )
  const errorNote = error && (
    <p role="alert" className="nf-note mt-3" data-tone="danger">
      {error}
    </p>
  )
  const filterPanel = (
    <Panel title="This filter" right="Not saved yet">
      <dl>
        {filterRows(state).map(([label, value]) => (
          <KV key={label} label={label} value={value} />
        ))}
      </dl>
      <Hint>Nothing is saved until you apply.</Hint>
    </Panel>
  )

  if (blind && trial) {
    return (
      <div className={GRID}>
        <Panel title="Blind test" right={`Round ${blind.index + 1} of ${blind.trials.length}`}>
          <RoundDots index={blind.index} total={blind.trials.length} />
          <NotHeardNotice effect="X and Y sound the same" />
          {errorNote}
          <p className="mt-3 text-[11px] text-[var(--nf-color-text-secondary)]">Listen</p>
          <div className="nf-segmented mt-1.5" role="group" aria-label="Listen">
            {(['x', 'y'] as const).map((pick) => (
              <button
                key={pick}
                type="button"
                className="nf-segment"
                aria-pressed={blind.playing === pick}
                onClick={() => play(pick)}
              >
                {pick.toUpperCase()}
              </button>
            ))}
          </div>
          {matched}
          <h3 className="mt-4 text-[13px] font-semibold leading-5">Which do you prefer?</h3>
          <div className="mt-2 flex flex-wrap items-center gap-2">
            <Button
              variant="secondary"
              size="sm"
              disabled={!blind.playedX || !blind.playedY}
              onClick={() => prefer('x')}
            >
              I prefer X
            </Button>
            <Button
              variant="secondary"
              size="sm"
              disabled={!blind.playedX || !blind.playedY}
              onClick={() => prefer('y')}
            >
              I prefer Y
            </Button>
          </div>
          {(!blind.playedX || !blind.playedY) && (
            <p className="nf-meta mt-2">Play X and Y first.</p>
          )}
          <Button variant="ghost" size="sm" className="mt-4" onClick={finishBlind}>
            Stop blind test
          </Button>
        </Panel>
        <Panel title="How it works">
          <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
            X and Y are Before and After in a random order. Listen to both as long as you like, then
            pick one.
          </p>
        </Panel>
      </div>
    )
  }

  if (blind) {
    const result = blindResult(blind.trials)
    return (
      <div className={GRID}>
        <Panel title="Blind test" right="Done">
          <p className="font-display text-[28px] font-semibold leading-8 tabular-nums">
            {result.preferredCorrected} of {result.total}
            <span className="ml-1.5 text-[12px] font-normal text-[var(--nf-color-text-secondary)]">
              rounds
            </span>
          </p>
          <p className="mt-1 text-[13px] font-semibold leading-5">{revealText(result)}</p>
          <table className="mt-3 w-full text-[11px]" data-testid="blind-rounds">
            <tbody>
              {blindRounds(blind.trials).map((row) => (
                <tr
                  key={row.round}
                  className="border-b border-[var(--nf-color-border-subtle)] last:border-b-0"
                >
                  <th scope="row" className="py-1.5 text-left font-medium">
                    Round {row.round}
                  </th>
                  <td className="py-1.5 text-[var(--nf-color-text-secondary)]">
                    You picked {row.picked}
                  </td>
                  <td className="py-1.5 text-[var(--nf-color-text-secondary)]">
                    {row.picked} was {row.was}
                  </td>
                  <td className="py-1.5 text-right">
                    <span className="nf-badge" data-tone={row.was === 'After' ? 'live' : undefined}>
                      {row.was}
                    </span>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          <Button variant="secondary" size="sm" className="mt-4" onClick={finishBlind}>
            Back to compare
          </Button>
        </Panel>
        {filterPanel}
      </div>
    )
  }

  return (
    <div className={GRID}>
      <Panel title="Compare">
        <div className="nf-segmented" role="group" aria-label="Compare">
          <button
            type="button"
            className="nf-segment"
            aria-pressed={side === 'before'}
            disabled={!canPlay}
            onClick={() => chooseSide('before')}
          >
            Before
          </button>
          <button
            type="button"
            className="nf-segment"
            aria-pressed={side === 'after'}
            disabled={!canPlay}
            onClick={() => chooseSide('after')}
          >
            After
          </button>
        </div>
        {matched}
        <p className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
          The louder one is turned down, so you hear the difference, not the volume.
        </p>
        {elsewhere && (
          <p role="status" className="nf-note mt-3" data-tone="warning">
            <span>
              This filter is for {measuredName}, but sound plays on {playing?.name}.{' '}
              <button
                type="button"
                className="font-semibold text-foreground hover:underline"
                onClick={() => run(listen(measured))}
              >
                Listen on {measuredName}
              </button>
            </span>
          </p>
        )}
        {canPlay && <NotHeardNotice effect="Before and After sound the same" />}
        {errorNote}
        {!room && !redesigning && (
          <p className="mt-2 text-[11px] leading-4 text-[var(--nf-color-feedback-warning)]">
            Design the correction in the strength step first.
          </p>
        )}
        {targetChoices.length > 0 && (
          <div className="mt-4 border-t border-[var(--nf-color-border-subtle)] pt-3">
            <p className="nf-eyebrow">Compare targets</p>
            <div className="nf-segmented mt-1.5" role="group" aria-label="Compare targets">
              {targetChoices.map((choice) => (
                <button
                  key={choice.label}
                  type="button"
                  className="nf-segment"
                  aria-pressed={sameRoomTarget(choice.target, state.draft.roomTarget)}
                  disabled={state.busy !== null}
                  onClick={() => switchTarget(choice.target)}
                >
                  {choice.label}
                </button>
              ))}
            </div>
            <p className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
              {redesigning
                ? 'Redesigning the filter…'
                : 'Switching targets redesigns the filter from your measurement. It does not measure again.'}
            </p>
          </div>
        )}
        <div className="nf-tile mt-4 flex flex-wrap items-center gap-3 px-3.5 py-3">
          <span
            aria-hidden="true"
            className="grid h-8 w-8 shrink-0 place-items-center rounded-full bg-[var(--nf-color-action-ghost-bg-hover)] font-mono text-[11px] font-semibold"
          >
            AB
          </span>
          <div className="min-w-0 flex-1">
            <p className="text-[12px] font-medium">Blind test</p>
            <p className="text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
              Five rounds. Pick the one you prefer without knowing which is which.
            </p>
          </div>
          <Button variant="secondary" size="sm" disabled={!canPlay} onClick={startBlind}>
            Start blind test
          </Button>
        </div>
      </Panel>
      {filterPanel}
    </div>
  )
}

const GRID = 'grid gap-4 lg:grid-cols-[minmax(0,1.4fr)_minmax(0,0.9fr)]'

/** Round progress: answered rounds filled, the current one ringed. */
function RoundDots({ index, total }: { index: number; total: number }) {
  return (
    <div className="flex gap-1.5" aria-hidden="true">
      {Array.from({ length: total }, (_, dot) => (
        <span
          key={dot}
          className="h-1.5 w-1.5 rounded-full"
          style={{
            background:
              dot <= index ? 'var(--nf-color-text-primary)' : 'var(--nf-color-border-subtle)',
            opacity: dot === index ? 1 : dot < index ? 0.6 : 1,
          }}
        />
      ))}
    </div>
  )
}
