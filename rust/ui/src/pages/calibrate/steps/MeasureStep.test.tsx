import { createMockSurveyEngine } from '@/lib/mock'
import { act, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { useSyncExternalStore } from 'react'
import { describe, expect, it, vi } from 'vitest'
import { LiveTrackingProvider, type LiveTracking } from '@/hooks/useLiveTracking'
import { NOT_LOCATING } from '@/lib/remoteView'
import {
  createDraft,
  type SurveyEngine,
  type SurveyProviders,
  type SurveyState,
} from '@/lib/survey'
import { primaryAction } from '../SurveySteps'
import { MeasureStep } from './MeasureStep'

const SPACING = 2.4
/** Where the listener really sits, in the grille-pair frame. */
const ANCHOR = { x: 1.0, y: 2.0 }
/** Spot 2 of the seat layout is 40 cm left of the seat. */
const SPOT_2 = { x: ANCHOR.x - 0.4, y: ANCHOR.y }

function tracking(
  at: { x: number; y: number } | null,
  options: { still?: boolean; lastMoveM?: number | null; state?: 'ok' | 'lost' } = {},
): LiveTracking {
  return {
    running: true,
    starting: false,
    held: [true, true],
    grille: { spacingM: SPACING, swapped: false },
    grilleFailed: false,
    position: {
      rangesM: [null, null],
      dot: at ? { xM: at.x, yM: at.y, uncertaintyM: 0.04, tracking: options.state ?? 'ok' } : null,
      still: options.still ?? false,
    },
    lastMoveM: options.lastMoveM ?? null,
    ended: null,
    error: null,
    hold: vi.fn(),
    restart: vi.fn(),
  }
}

function Harness({ engine, live }: { engine: SurveyEngine; live: LiveTracking | null }) {
  const state = useSyncExternalStore(engine.subscribe, engine.getState)
  const body = <MeasureStep state={state} engine={engine} onCancel={() => undefined} />
  return live ? <LiveTrackingProvider value={live}>{body}</LiveTrackingProvider> : body
}

function measuringEngine(
  options: { seatDone?: boolean; anchored?: boolean; providers?: SurveyProviders } = {},
) {
  const draft = createDraft({ step: 'measure' })
  draft.setup = { ...draft.setup, channelMode: 'both' }
  if (options.seatDone) {
    draft.points[0] = { ...draft.points[0], captured: true, channels: { both: true } }
  }
  const engine = createMockSurveyEngine({
    persist: false,
    tickMs: 1,
    ticks: 2,
    initialDraft: draft,
    providers: options.providers,
  })
  engine.resumeSurvey()
  if (options.anchored) engine.setSeatAnchor({ xM: ANCHOR.x, yM: ANCHOR.y })
  return engine
}

describe('MeasureStep with live locating', () => {
  it('shows the live dot and the seat-first guidance', () => {
    const engine = measuringEngine()
    render(<Harness engine={engine} live={tracking({ x: 1.4, y: 2.3 })} />)
    expect(screen.getByTestId('map-you')).toHaveAttribute('data-tracking', 'ok')
    expect(screen.getByText('You')).toBeInTheDocument()
    expect(screen.getByTestId('measure-status')).toHaveTextContent(
      'Sit at your main seat. Hold the mic at ear height.',
    )
    expect(screen.getByText('Hold still inside a glowing ring.')).toBeInTheDocument()
  })

  it('measures the seat wherever the mic holds still and anchors the rings there', async () => {
    const engine = measuringEngine()
    const capture = vi.spyOn(engine, 'capturePoint')
    const { rerender } = render(<Harness engine={engine} live={tracking(ANCHOR)} />)
    // No ring gates the seat, so moving there is not a hold-still.
    expect(screen.queryByTestId('hold-still')).not.toBeInTheDocument()
    rerender(<Harness engine={engine} live={tracking(ANCHOR, { still: true })} />)
    await waitFor(() => expect(engine.getState().draft.points[0].captured).toBe(true))
    expect(capture).toHaveBeenCalledTimes(1)
    expect(engine.getState().seatAnchor).toEqual({ xM: ANCHOR.x, yM: ANCHOR.y })
  })

  it('asks to hold still inside the next ring before it measures', () => {
    const engine = measuringEngine({ seatDone: true, anchored: true })
    const capture = vi.spyOn(engine, 'capturePoint')
    const { rerender } = render(
      <Harness engine={engine} live={tracking({ x: SPOT_2.x + 0.2, y: SPOT_2.y })} />,
    )
    expect(screen.getByTestId('measure-status')).toHaveTextContent('Move to a glowing ring.')
    rerender(<Harness engine={engine} live={tracking({ x: SPOT_2.x + 0.03, y: SPOT_2.y })} />)
    expect(screen.getByTestId('hold-still')).toHaveTextContent('Measuring starts in a moment.')
    expect(screen.getByTestId('measure-status')).toHaveTextContent('You are inside the ring')
    expect(capture).not.toHaveBeenCalled()
  })

  it('captures once when the mic holds still in the ring', () => {
    const engine = measuringEngine({ seatDone: true, anchored: true })
    const capture = vi.spyOn(engine, 'capturePoint').mockResolvedValue()
    const { rerender } = render(
      <Harness engine={engine} live={tracking(SPOT_2, { still: true })} />,
    )
    rerender(<Harness engine={engine} live={tracking(SPOT_2, { still: true })} />)
    rerender(
      <Harness
        engine={engine}
        live={tracking({ x: SPOT_2.x + 0.01, y: SPOT_2.y }, { still: true })}
      />,
    )
    expect(capture).toHaveBeenCalledTimes(1)
  })

  it('falls back to tap capture when the seat has no anchor', () => {
    const engine = measuringEngine({ seatDone: true })
    const capture = vi.spyOn(engine, 'capturePoint')
    render(<Harness engine={engine} live={tracking(SPOT_2, { still: true })} />)
    expect(screen.getByTestId('capture-now')).toBeEnabled()
    expect(screen.getByTestId('map-you')).toBeInTheDocument()
    expect(capture).not.toHaveBeenCalled()
  })

  it('says when it cannot hear the clicks', () => {
    const engine = measuringEngine()
    render(<Harness engine={engine} live={tracking(ANCHOR, { state: 'lost' })} />)
    expect(screen.getByTestId('measure-status')).toHaveTextContent(
      'Can’t hear the clicks — move closer to the seat',
    )
    expect(screen.getByTestId('map-you')).toHaveAttribute('data-tracking', 'lost')
  })

  it('retries a moved sweep once, then offers Retry or Skip spot', async () => {
    const gates: Array<() => void> = []
    const capture = vi.fn<NonNullable<SurveyProviders['capture']>>(
      async (_draft, point, channel) => {
        await new Promise<void>((resolve) => gates.push(resolve))
        return {
          capture: {
            handle: `test/${point.id}/${channel}`,
            pointId: point.id,
            label: point.label,
            channel,
            sampleRate: 48_000,
            preview: [],
            peakDb: -8,
            levelDb: -18,
            directDelayMs: 3,
            snrDb: 44,
            rt60S: 0.3,
            driftPpm: null,
            driftWarning: null,
            clipped: false,
          },
          summary: { pointId: point.id, channel, accepted: true, message: 'ok' },
        }
      },
    )
    const engine = measuringEngine({ seatDone: true, anchored: true, providers: { capture } })
    const user = userEvent.setup()
    const { rerender } = render(
      <Harness engine={engine} live={tracking(SPOT_2, { still: true })} />,
    )
    await waitFor(() => expect(capture).toHaveBeenCalledTimes(1))
    expect(screen.getByTestId('measure-status')).toHaveTextContent('You are inside the ring')
    expect(screen.getByText('Measuring spot 2…')).toBeInTheDocument()

    // The mic moved 5 cm across the sweep: the spot is measured again at once.
    rerender(<Harness engine={engine} live={tracking(SPOT_2, { still: true, lastMoveM: 0.05 })} />)
    await act(async () => gates.shift()!())
    await waitFor(() => expect(capture).toHaveBeenCalledTimes(2))
    expect(screen.getByTestId('capture-retrying')).toHaveTextContent('You moved during the sweep')
    expect(screen.getByTestId('capture-retrying')).toHaveTextContent('Retrying…')

    // It moved again: no third sweep by itself.
    rerender(<Harness engine={engine} live={tracking(SPOT_2, { still: true, lastMoveM: 0.06 })} />)
    await act(async () => gates.shift()!())
    const prompt = await screen.findByTestId('capture-retry-or-skip')
    expect(prompt).toHaveTextContent('Spot 2 did not measure cleanly')
    expect(prompt).toHaveTextContent('You moved again. Try once more, or skip this spot.')
    expect(capture).toHaveBeenCalledTimes(2)
    expect(engine.getState().draft.points[1].captured).toBe(false)

    await user.click(screen.getByRole('button', { name: 'Skip spot' }))
    expect(engine.getState().draft.points[1].skipped).toBe(true)
    expect(screen.queryByTestId('capture-retry-or-skip')).not.toBeInTheDocument()
  })
})

describe('MeasureStep without live locating', () => {
  it('holds Capture with a reason while a vanished output is unconfirmed', () => {
    const engine = measuringEngine()
    const state: SurveyState = {
      ...engine.getState(),
      pendingOutput: {
        from: 'MacBook Speakers',
        to: { uid: 'hp', name: 'USB Headphones', outputChannels: 2 },
      },
    }
    render(<MeasureStep state={state} engine={engine} onCancel={() => undefined} />)
    expect(screen.getByTestId('capture-now')).toBeDisabled()
    expect(screen.getByTestId('capture-blocked-reason')).toHaveTextContent(
      'Confirm the new output first.',
    )
  })

  it('says why the first spot takes longer, and only there', () => {
    const first = render(<Harness engine={measuringEngine()} live={null} />)
    expect(screen.getByTestId('measured-twice')).toHaveTextContent(
      'This spot takes longer: every sweep plays twice, to check that the microphone does not change the sound.',
    )
    first.unmount()
    render(<Harness engine={measuringEngine({ seatDone: true })} live={null} />)
    expect(screen.queryByTestId('measured-twice')).not.toBeInTheDocument()
  })

  it('numbers the spots and captures on tap', async () => {
    const engine = measuringEngine()
    const capture = vi.spyOn(engine, 'capturePoint').mockResolvedValue()
    render(<Harness engine={engine} live={null} />)
    expect(screen.getByText(NOT_LOCATING)).toBeInTheDocument()
    expect(screen.getByTestId('measure-status')).toHaveTextContent(
      'Go to spot 1 and hold the mic at ear height.',
    )
    expect(screen.queryByTestId('skip-spot')).not.toBeInTheDocument()
    expect(screen.getByTestId('stop-note')).toHaveTextContent('Stop here appears after 5 spots.')
    await userEvent.click(screen.getByTestId('capture-now'))
    expect(capture).toHaveBeenCalledTimes(1)
  })

  it('shows the settled notice and offers Continue', () => {
    const engine = measuringEngine()
    const base = engine.getState()
    const state: SurveyState = {
      ...base,
      draft: {
        ...base.draft,
        points: base.draft.points.map((point, index) =>
          index < 7 ? { ...point, captured: true, channels: { both: true } } : point,
        ),
      },
      convergence: { spots: 7, changeDb: 0.2, settled: true, atCap: false },
      convergenceHistory: [
        { spots: 6, changeDb: 0.3 },
        { spots: 7, changeDb: 0.2 },
      ],
    }
    render(<MeasureStep state={state} engine={engine} onCancel={() => undefined} />)
    expect(screen.getByTestId('settled-notice')).toHaveTextContent('Results have settled')
    expect(screen.getByTestId('measure-status')).toHaveTextContent('7 spots measured')
    expect(screen.getByTestId('settle-line')).toHaveTextContent('Settled: 0.2 dB change')
    expect(screen.getByTestId('spots-measured')).toHaveTextContent('7')
    expect(screen.queryByTestId('stop-here')).not.toBeInTheDocument()
    expect(screen.queryByTestId('skip-spot')).not.toBeInTheDocument()
    expect(primaryAction(state)).toMatchObject({ label: 'Continue', action: 'finish' })
    // With live locating the footer only moves on; without it, it captures.
    const early = { ...state, convergence: null, analysis: null }
    expect(primaryAction(early, true)).toMatchObject({ label: 'Continue', action: 'finish' })
    expect(primaryAction(early, false)).toMatchObject({
      label: 'Capture',
      action: 'capture',
      disabled: false,
    })
    // A replaced microphone without an answer holds the footer too.
    const setup = { ...early.draft.setup, askMicFile: true }
    expect(primaryAction({ ...early, draft: { ...early.draft, setup } }, false)).toMatchObject({
      disabled: true,
      hint: 'Choose the calibration file of the new microphone first.',
    })
  })

  it('offers only Reconnect when the phone mic leaves', async () => {
    const engine = measuringEngine()
    const base = engine.getState()
    const state: SurveyState = {
      ...base,
      phone: 'failed',
      draft: { ...base.draft, setup: { ...base.draft.setup, micSource: 'phone' } },
    }
    const pair = vi.fn()
    render(
      <MeasureStep state={state} engine={engine} onCancel={() => undefined} onPairPhone={pair} />,
    )
    const card = screen.getByTestId('phone-disconnected')
    expect(card).toHaveTextContent('The phone is your mic, so measuring is paused.')
    expect(screen.queryByText('Continue on computer')).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Reconnect' }))
    expect(pair).toHaveBeenCalledTimes(1)
  })
})
