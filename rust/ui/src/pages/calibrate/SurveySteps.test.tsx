import { LEVEL_READINGS, createMockSurveyEngine } from '@/lib/mock'
import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { STEP_INDEX } from '@/lib/survey'
import { SurveyStepBody, filterApplied, footerNote, stepContext } from './SurveySteps'

describe('survey output routing', () => {
  it('offers output pairs from the device and labels the combined capture', () => {
    const engine = createMockSurveyEngine({ persist: false })
    engine.startSurvey()
    engine.setSetup({ outputChannels: 6 })
    render(
      <SurveyStepBody
        state={engine.getState()}
        engine={engine}

        onCancel={vi.fn()}
      />,
    )
    // The pickers live behind Change; Done applies the buffered picks.
    fireEvent.click(screen.getByTestId('setup-change'))
    const select = screen.getByLabelText('Speakers')
    expect(screen.getByRole('option', { name: 'Outputs 1 and 2' })).toBeInTheDocument()
    expect(screen.getByRole('option', { name: 'Outputs 3 and 4' })).toBeInTheDocument()
    expect(screen.getByRole('option', { name: 'Outputs 5 and 6' })).toBeInTheDocument()
    fireEvent.change(select, { target: { value: '2' } })
    fireEvent.click(screen.getByRole('button', { name: 'Done' }))
    expect(engine.getState().draft.setup.outputPair).toBe(2)
    engine.setSetup({ channelMode: 'both' })
    // The channel chips show while a spot is measured.
    const state = { ...engine.getState(), stepIndex: STEP_INDEX.measure, busy: 'capture' as const }
    render(<SurveyStepBody state={state} engine={engine} onCancel={vi.fn()} />)
    expect(screen.getByTestId('channel-both')).toHaveTextContent('Summed')
    engine.dispose()
  })
})

describe('survey step meta', () => {
  it('names the speaker in hand and never says that both were found', () => {
    const engine = createMockSurveyEngine({ persist: false })
    engine.startSurvey()
    const base = { ...engine.getState(), stepIndex: STEP_INDEX.speakers }
    const withAnchors = (anchors: string[]) => ({ ...base, draft: { ...base.draft, anchors } })
    expect(stepContext(withAnchors([]))).toBe('Left speaker')
    expect(stepContext(withAnchors(['left']))).toBe('Right speaker')
    expect(stepContext(withAnchors(['left', 'right']))).toBe('Left and right')
  })

  it('names the result of the level check in words', () => {
    const engine = createMockSurveyEngine({ persist: false })
    engine.startSurvey()
    const level = LEVEL_READINGS['too-quiet']
    const state = { ...engine.getState(), stepIndex: STEP_INDEX.levels, level }
    expect(stepContext(state)).toBe('Too quiet')
  })

  it('gives the apply footer its note once correction is on', () => {
    const engine = createMockSurveyEngine({ persist: false })
    engine.startSurvey()
    const apply = { ...engine.getState(), stepIndex: STEP_INDEX.apply }
    expect(footerNote(apply)).toBe('Draft saved after every spot.')
    expect(footerNote({ ...apply, accepted: true })).toBe('Room correction is on.')
  })

  it('treats the filter as applied once it is verified', () => {
    const engine = createMockSurveyEngine({ persist: false })
    engine.startSurvey()
    const apply = { ...engine.getState(), stepIndex: STEP_INDEX.apply }
    expect(filterApplied(apply)).toBe(false)
    expect(filterApplied({ ...apply, accepted: true })).toBe(true)
    expect(filterApplied({ ...apply, stepIndex: STEP_INDEX.listen, accepted: true })).toBe(false)
  })
})
