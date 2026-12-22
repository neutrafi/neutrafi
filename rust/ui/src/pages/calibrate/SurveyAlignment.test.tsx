import { buildAnalysis, createMockSurveyEngine } from '@/lib/mock'
import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { createDraft, createInitialState, STEP_INDEX } from '@/lib/survey'
import { SurveyStepBody } from './SurveySteps'
import { AppearanceProvider } from '@/components/AppearanceProvider'

describe('arrival alignment control', () => {
  it('defaults on for an asymmetric measurement and sends the toggle change', () => {
    const draft = createDraft()
    const state = {
      ...createInitialState(draft),
      stepIndex: STEP_INDEX.strength,
      analysis: { ...buildAnalysis(draft), delayMatchMs: -1.25 },
    }
    const engine = createMockSurveyEngine()
    const setCorrection = vi.spyOn(engine, 'setCorrection')
    render(
      <AppearanceProvider>
        <SurveyStepBody state={state} engine={engine} onCancel={vi.fn()} />
      </AppearanceProvider>,
    )
    const toggle = screen.getByRole('checkbox', { name: 'Align arrival times' })
    expect(toggle).toBeChecked()
    expect(screen.getByText('Left 1.25 ms · Right 0.00 ms')).toBeInTheDocument()
    fireEvent.click(toggle)
    expect(setCorrection).toHaveBeenCalledWith({ alignArrival: false })
  })

  it.each([
    [null, 'Needs a wired microphone and the loopback cable as timing.'],
    [25, 'The measured difference is over 20 ms.'],
  ])('says why it is off for a difference of %s ms', (delayMatchMs, reason) => {
    const draft = createDraft()
    const state = {
      ...createInitialState(draft),
      stepIndex: STEP_INDEX.strength,
      analysis: { ...buildAnalysis(draft), delayMatchMs },
    }
    render(
      <AppearanceProvider>
        <SurveyStepBody state={state} engine={createMockSurveyEngine()} onCancel={vi.fn()} />
      </AppearanceProvider>,
    )
    expect(screen.getByRole('checkbox', { name: 'Align arrival times' })).toBeDisabled()
    expect(screen.getByText(reason)).toBeInTheDocument()
  })
})
