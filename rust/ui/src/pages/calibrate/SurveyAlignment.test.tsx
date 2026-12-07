import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import {
  buildAnalysis,
  createDraft,
  createInitialState,
  createMockSurveyEngine,
  STEP_INDEX,
} from '@/lib/survey'
import { SurveyStepBody } from './SurveySteps'
import { AppearanceProvider } from '@/components/AppearanceProvider'

describe('arrival alignment control', () => {
  it('defaults on for an asymmetric measurement and sends the toggle change', () => {
    const draft = createDraft()
    const state = {
      ...createInitialState(draft),
      stepIndex: STEP_INDEX.design,
      analysis: { ...buildAnalysis(draft), delayMatchMs: -1.25 },
    }
    const engine = createMockSurveyEngine()
    const setCorrection = vi.spyOn(engine, 'setCorrection')
    render(
      <AppearanceProvider>
        <SurveyStepBody state={state} engine={engine} onOpenPhone={vi.fn()} onCancel={vi.fn()} />
      </AppearanceProvider>,
    )
    const toggle = screen.getByRole('checkbox', { name: 'Align arrival times' })
    expect(toggle).toBeChecked()
    expect(screen.getByText('Left 1.25 ms · Right 0.00 ms')).toBeInTheDocument()
    fireEvent.click(toggle)
    expect(setCorrection).toHaveBeenCalledWith({ alignArrival: false })
  })
})
