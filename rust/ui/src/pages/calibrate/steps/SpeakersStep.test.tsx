import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { LiveTrackingProvider, type LiveTracking } from '@/hooks/useLiveTracking'
import type { SpeakerCheck, SurveyEngine, SurveyState } from '@/lib/survey'
import { SpeakersStep } from './SpeakersStep'

function setup(
  overrides: Partial<LiveTracking> = {},
  speakerCheck: SpeakerCheck = 'skipped',
  micSource: 'device' | 'phone' = 'device',
) {
  const tracking: LiveTracking = {
    running: true,
    starting: false,
    held: [false, false],
    grille: null,
    grilleFailed: false,
    position: null,
    lastMoveM: null,
    ended: null,
    error: null,
    hold: vi.fn(),
    restart: vi.fn(),
    ...overrides,
  }
  const engine = {
    setSpeakerCheck: vi.fn(),
    swapOutputChannels: vi.fn(),
    next: vi.fn(),
  } as unknown as SurveyEngine
  const state = {
    draft: { speakerCheck, setup: { micSource } },
    busy: null,
    error: null,
  } as unknown as SurveyState
  const view = render(
    <LiveTrackingProvider value={tracking}>
      <SpeakersStep state={state} engine={engine} />
    </LiveTrackingProvider>,
  )
  return { tracking, engine, state, ...view }
}

describe('SpeakersStep with live locating', () => {
  it('asks for the left hold when the step opens', () => {
    const { tracking } = setup()
    expect(tracking.hold).toHaveBeenCalledTimes(1)
    expect(tracking.hold).toHaveBeenCalledWith(0)
    expect(screen.getByText('Hold the mic 2–3 cm from the left speaker')).toBeInTheDocument()
    expect(screen.getByText('Listening for clicks…')).toBeInTheDocument()
  })

  it('asks for the right hold once the left one is in', () => {
    const { tracking } = setup({ held: [true, false] })
    expect(tracking.hold).toHaveBeenCalledTimes(1)
    expect(tracking.hold).toHaveBeenCalledWith(1)
    expect(screen.getByText('Now hold the mic 2–3 cm from the right speaker')).toBeInTheDocument()
    expect(screen.getByText('Left found')).toBeInTheDocument()
  })

  it('shows the spacing when the grille arrives', () => {
    setup({ held: [true, true], grille: { spacingM: 1.876, swapped: false } })
    expect(screen.getByText('Both speakers found')).toBeInTheDocument()
    expect(screen.getByText('Speakers are 1.88 m apart')).toBeInTheDocument()
    expect(screen.getByText('1.88 m')).toBeInTheDocument()
    expect(screen.getByText('2 of 2 found')).toBeInTheDocument()
  })

  it('confirms both speakers into the draft only for a clean grille', () => {
    const clean = setup({ held: [true, true], grille: { spacingM: 2, swapped: false } }, 'pending')
    expect(clean.engine.setSpeakerCheck).toHaveBeenCalledWith('found')
    const swapped = setup({ grille: { spacingM: 2, swapped: true } }, 'pending')
    expect(swapped.engine.setSpeakerCheck).not.toHaveBeenCalled()
  })

  it('offers to swap the channels when the grille is swapped', () => {
    const { tracking, engine } = setup({
      held: [true, true],
      grille: { spacingM: 2, swapped: true },
    })
    expect(screen.getByText('Left and right are swapped')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Swap channels' }))
    expect(engine.swapOutputChannels).toHaveBeenCalledTimes(1)
    expect(tracking.restart).toHaveBeenCalledTimes(1)
  })

  it('can be skipped while it waits for the mic', () => {
    const { engine } = setup({}, 'pending')
    fireEvent.click(screen.getByRole('button', { name: 'Skip' }))
    expect(engine.setSpeakerCheck).toHaveBeenLastCalledWith('skipped')
    expect(engine.next).toHaveBeenCalledTimes(1)
  })

  it('retries from the grille when no speaker is found', () => {
    const { tracking, engine } = setup({ grilleFailed: true }, 'pending')
    expect(screen.getByText('No speaker was found')).toBeInTheDocument()
    expect(screen.getByText('Find your speakers')).toBeInTheDocument()
    expect(screen.getByText(/^Check that both are on and connected/)).toHaveTextContent(
      'You can also continue without it.',
    )
    // A room whose speakers the check cannot hear must not hold the survey.
    expect(engine.setSpeakerCheck).toHaveBeenCalledWith('skipped')
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }))
    expect(tracking.restart).toHaveBeenCalledTimes(1)
  })

  it('keeps the speaker it found when the other one is missing', () => {
    setup({ held: [true, false], grilleFailed: true })
    expect(screen.getByText('Only one speaker was found')).toBeInTheDocument()
    expect(screen.getByText('1 of 2 found')).toBeInTheDocument()
    expect(screen.getByText('Not found')).toBeInTheDocument()
    expect(screen.queryByText('Listening…')).toBeNull()
  })
})

describe('SpeakersStep without live locating', () => {
  it('says that no clicks play, why, and starts locating again', () => {
    const { tracking } = setup({ running: false, error: 'The microphone is in use.' })
    const notice = screen.getByTestId('not-locating')
    expect(notice).toHaveTextContent('Locating is not running, so no clicks play')
    expect(notice).toHaveTextContent('The microphone is in use.')
    expect(screen.getAllByText(/The microphone is in use/)).toHaveLength(1)
    expect(screen.queryByText(/Quiet clicks play/)).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }))
    expect(tracking.restart).toHaveBeenCalledTimes(1)
  })

  it('names a session that ended by itself', () => {
    setup({ running: false, ended: 'disconnected' })
    expect(screen.getByTestId('not-locating')).toHaveTextContent(
      'The microphone or the speakers stopped.',
    )
    expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument()
  })

  it('asks for the phone when it is not connected, because a new try cannot help', () => {
    setup({ running: false }, 'skipped', 'phone')
    expect(screen.getByTestId('not-locating')).toHaveTextContent('Connect your phone.')
    expect(screen.queryByRole('button', { name: 'Try again' })).toBeNull()
  })

  it('waits while the clicks start and keeps the speakers that are marked', () => {
    const { engine } = setup({ running: false, starting: true })
    expect(screen.getByText('Starting the clicks…')).toBeInTheDocument()
    expect(screen.queryByTestId('not-locating')).toBeNull()
    expect(engine.setSpeakerCheck).not.toHaveBeenCalled()
  })

  it('lets the survey go on and says what is missing then', () => {
    const { engine } = setup({ running: false, error: 'The microphone is in use.' }, 'pending')
    expect(engine.setSpeakerCheck).toHaveBeenCalledWith('skipped')
    expect(screen.getByTestId('not-locating')).toHaveTextContent(
      'You can also continue without it.',
    )
    expect(screen.getAllByText('Not found')).toHaveLength(2)
  })
})
