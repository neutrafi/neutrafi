import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { createMockSurveyEngine, STEP_INDEX } from '@/lib/survey'
import { SurveyStepBody } from './SurveySteps'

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
    const select = screen.getByLabelText('Output channels')
    expect(screen.getByRole('option', { name: '1/2' })).toBeInTheDocument()
    expect(screen.getByRole('option', { name: '3/4' })).toBeInTheDocument()
    expect(screen.getByRole('option', { name: '5/6' })).toBeInTheDocument()
    fireEvent.change(select, { target: { value: '2' } })
    expect(engine.getState().draft.setup.outputPair).toBe(2)
    engine.setSetup({ channelMode: 'both' })
    // The channel chips show while a spot is measured.
    const state = { ...engine.getState(), stepIndex: STEP_INDEX.measure, busy: 'capture' as const }
    render(<SurveyStepBody state={state} engine={engine} onCancel={vi.fn()} />)
    expect(screen.getByTestId('channel-both')).toHaveTextContent('Summed')
    engine.dispose()
  })
})
