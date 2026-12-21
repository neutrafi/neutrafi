import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { LiveTrackingProvider, type LiveTracking } from '@/hooks/useLiveTracking'
import type { SurveyEngine, SurveyState } from '@/lib/survey'
import { SpeakersStep } from './SpeakersStep'

function setup(overrides: Partial<LiveTracking> = {}, anchors: string[] = ['left', 'right']) {
  const tracking: LiveTracking = {
    running: true,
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
    toggleAnchor: vi.fn(),
    swapOutputChannels: vi.fn(),
    testChirps: vi.fn(),
  } as unknown as SurveyEngine
  const state = { draft: { anchors }, busy: null, error: null } as unknown as SurveyState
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
    const clean = setup({ held: [true, true], grille: { spacingM: 2, swapped: false } }, [])
    expect(clean.engine.toggleAnchor).toHaveBeenCalledWith('left')
    expect(clean.engine.toggleAnchor).toHaveBeenCalledWith('right')
    const swapped = setup({ grille: { spacingM: 2, swapped: true } }, [])
    expect(swapped.engine.toggleAnchor).not.toHaveBeenCalled()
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

  it('retries from the grille when the holds hear no clicks', () => {
    const { tracking } = setup({ grilleFailed: true })
    expect(screen.getByText('No clicks heard')).toBeInTheDocument()
    expect(
      screen.getByText('Check that it is on and connected, then try again.'),
    ).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }))
    expect(tracking.restart).toHaveBeenCalledTimes(1)
  })

  it('blames the side whose hold did not complete', () => {
    const { tracking, state, engine, rerender } = setup({ held: [true, false] })
    rerender(
      <LiveTrackingProvider value={{ ...tracking, held: [false, false], grilleFailed: true }}>
        <SpeakersStep state={state} engine={engine} />
      </LiveTrackingProvider>,
    )
    expect(screen.getByText('No sound from the right speaker')).toBeInTheDocument()
  })
})

describe('SpeakersStep without live locating', () => {
  it('shows the manual check and keeps the speaker inputs under a disclosure', () => {
    const { engine } = setup({ running: false })
    expect(screen.getByText('Did that come from the left or right speaker?')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Play again' }))
    expect(engine.testChirps).toHaveBeenCalledTimes(1)
    expect(screen.getByText('Enter speaker distances')).toBeInTheDocument()
    expect(screen.getByRole('group', { name: 'Reference speakers' })).toBeInTheDocument()
    expect(screen.getByLabelText('Distance L')).toBeInTheDocument()
  })

  it('starts the distance fields empty and requires valid distances before answering', () => {
    setup({ running: false })
    const left = screen.getByLabelText('Distance L')
    const right = screen.getByLabelText('Distance R')
    const height = screen.getByLabelText('Mic height')
    expect(left).toHaveValue('')
    expect(right).toHaveValue('')
    expect(height).toHaveValue('')
    expect(screen.getByRole('button', { name: /^Left$/ })).toBeDisabled()
    expect(screen.getByRole('button', { name: /^Right$/ })).toBeDisabled()
    expect(screen.getByTestId('speaker-distance-note')).toHaveTextContent(
      'Enter the left, right and mic height distances',
    )

    fireEvent.change(left, { target: { value: '2.10' } })
    fireEvent.change(right, { target: { value: '2.05' } })
    fireEvent.change(height, { target: { value: '1.20' } })
    expect(screen.getByRole('button', { name: /^Left$/ })).toBeEnabled()
    expect(screen.getByRole('button', { name: /^Right$/ })).toBeEnabled()
    expect(screen.queryByTestId('speaker-distance-note')).toBeNull()

    fireEvent.change(height, { target: { value: '20' } })
    expect(screen.getByRole('button', { name: /^Left$/ })).toBeDisabled()
    expect(screen.getByTestId('speaker-distance-note')).toHaveTextContent(
      'Distances must be between 0.3 and 10 m.',
    )
  })

  it('records the person’s answer in the speakers card', () => {
    setup({ running: false })
    fireEvent.change(screen.getByLabelText('Distance L'), { target: { value: '2.10' } })
    fireEvent.change(screen.getByLabelText('Distance R'), { target: { value: '2.05' } })
    fireEvent.change(screen.getByLabelText('Mic height'), { target: { value: '1.20' } })
    fireEvent.click(screen.getByRole('button', { name: /^Left$/ }))
    expect(screen.getByText('Found')).toBeInTheDocument()
    expect(screen.getByText('1 of 2 found')).toBeInTheDocument()
  })
})
