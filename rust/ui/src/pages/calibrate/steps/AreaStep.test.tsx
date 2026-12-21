import { createMockSurveyEngine } from '@/lib/mock'
import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { useSyncExternalStore } from 'react'
import { describe, expect, it } from 'vitest'
import { createDraft, type SurveyEngine } from '@/lib/survey'
import { AreaStep } from './AreaStep'

function Harness({ engine }: { engine: SurveyEngine }) {
  const state = useSyncExternalStore(engine.subscribe, engine.getState)
  return <AreaStep state={state} engine={engine} />
}

describe('AreaStep', () => {
  it('offers seat and sofa cards, seat first, and switches the layout', async () => {
    const engine = createMockSurveyEngine({ persist: false })
    engine.startSurvey()
    render(<Harness engine={engine} />)
    const seat = screen.getByTestId('survey-area-seat')
    const sofa = screen.getByTestId('survey-area-sofa')
    expect(seat).toHaveAttribute('aria-pressed', 'true')
    expect(seat).toHaveTextContent(
      'Best for one listener. Spots stay within about 40 cm of your head.',
    )
    expect(sofa).toHaveTextContent('Best when several people listen. Spots spread across the sofa.')
    expect(screen.getByText('Either way, the first spot is your seat.')).toBeInTheDocument()

    await userEvent.click(sofa)
    expect(sofa).toHaveAttribute('aria-pressed', 'true')
    expect(engine.getState().draft.area).toBe('sofa')
  })

  it('locks the area once a spot is measured', () => {
    const draft = createDraft({ step: 'area' })
    draft.points[0] = { ...draft.points[0], captured: true }
    const engine = createMockSurveyEngine({ persist: false, initialDraft: draft })
    engine.resumeSurvey()
    render(<Harness engine={engine} />)
    expect(screen.getByTestId('survey-area-sofa')).toBeDisabled()
    expect(
      screen.getByText('The area is fixed once a spot is measured. Start over to change it.'),
    ).toBeInTheDocument()
  })
})
