import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import { DesignStep } from './DesignStep'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import {
  createDraft,
  createMockSurveyEngine,
  strengthCorrection,
  STEP_INDEX,
  type SurveyState,
} from '@/lib/survey'

function renderStep(
  engine = createMockSurveyEngine({ persist: false }),
  patch: Partial<SurveyState> = {},
) {
  const state: SurveyState = {
    ...engine.getState(),
    stepIndex: STEP_INDEX.strength,
    ...patch,
  }
  const view = render(
    <AppearanceProvider>
      <DesignStep state={state} engine={engine} />
    </AppearanceProvider>,
  )
  return { state, engine, view }
}

describe('DesignStep', () => {
  it('offers the three strengths and applies the chosen preset', async () => {
    const user = userEvent.setup()
    const { state, engine, view } = renderStep()
    const group = screen.getByRole('group', { name: 'Correction strength' })
    expect(within(group).getByRole('button', { name: 'Normal' })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
    expect(within(group).getByRole('button', { name: 'Gentle' })).toHaveAttribute(
      'aria-pressed',
      'false',
    )
    expect(within(group).getByText('Default')).toBeInTheDocument()
    expect(screen.getByTestId('strength-description')).toHaveTextContent(
      'Up to +3 dB boost, −12 dB cut',
    )

    await user.click(within(group).getByRole('button', { name: 'Gentle' }))
    expect(engine.getState().draft.correction).toMatchObject(strengthCorrection('gentle'))
    view.rerender(
      <AppearanceProvider>
        <DesignStep state={{ ...state, draft: engine.getState().draft }} engine={engine} />
      </AppearanceProvider>,
    )
    expect(screen.getByTestId('strength-description')).toHaveTextContent(
      "Tames the worst peaks and keeps most of the room's character.",
    )
    expect(screen.getByTestId('strength-description')).toHaveTextContent(
      'Up to +1.5 dB boost, −6 dB cut',
    )
  })

  it('follows the mic for the range and warns on a phone without a file', async () => {
    const user = userEvent.setup()
    const base = createDraft()
    const engine = createMockSurveyEngine({
      persist: false,
      initialDraft: createDraft({ setup: { ...base.setup, micSource: 'phone' } }),
    })
    const { state, view } = renderStep(engine)

    expect(screen.getByTestId('strength-range')).toHaveTextContent(
      'Phone mic without a calibration file: correction stays in the bass.',
    )
    expect(
      screen.getByText('Phone mics vary above 350 Hz. Full range can make the sound worse.'),
    ).toBeInTheDocument()

    await user.click(screen.getByRole('checkbox', { name: 'Use full range' }))
    expect(engine.getState().draft.correction.fullRange).toBe(true)
    view.rerender(
      <AppearanceProvider>
        <DesignStep state={{ ...state, draft: engine.getState().draft }} engine={engine} />
      </AppearanceProvider>,
    )
    expect(screen.getByTestId('strength-range')).toHaveTextContent('Corrects 20 Hz–10 kHz.')
  })

  it('says the correction covers the full range with a calibration file', () => {
    const engine = createMockSurveyEngine({
      persist: false,
      initialDraft: createDraft({
        micId: 'imported',
        importedMic: {
          fileName: 'umik.txt',
          model: 'UMIK-1',
          serial: '700-1234',
          orientation: 0,
          pointCount: 10,
          minHz: 20,
          maxHz: 20_000,
        },
      }),
    })
    renderStep(engine)
    expect(screen.getByTestId('strength-range')).toHaveTextContent(
      'Your mic has a calibration file, so correction covers the full range.',
    )
    expect(screen.getByText('UMIK-1 · calibrated')).toBeInTheDocument()
  })
})
