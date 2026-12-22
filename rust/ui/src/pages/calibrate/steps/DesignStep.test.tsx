import { createMockSurveyEngine } from '@/lib/mock'
import { fireEvent, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { DesignStep } from './DesignStep'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import {
  createDraft,
  strengthCorrection,
  STEP_INDEX,
  type CorrectionDesign,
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
  it('designs by itself when it opens and when a setting changes', async () => {
    const user = userEvent.setup()
    const engine = createMockSurveyEngine({ persist: false })
    const designCorrection = vi.fn().mockResolvedValue(undefined)
    engine.designCorrection = designCorrection
    renderStep(engine)
    expect(designCorrection).toHaveBeenCalledTimes(1)
    await user.click(screen.getByRole('button', { name: 'Gentle' }))
    expect(designCorrection).toHaveBeenCalledTimes(2)
  })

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

  it('stays in the bass when a phone without a file measured some spots', () => {
    const base = createDraft()
    const [first, ...others] = base.points
    const engine = createMockSurveyEngine({
      persist: false,
      initialDraft: createDraft({
        setup: { ...base.setup, micSource: 'device', inputUid: 'umik' },
        points: [{ ...first, captured: true, active: true, mic: 'phone:a' }, ...others],
      }),
    })
    renderStep(engine)
    expect(screen.getByTestId('strength-range')).toHaveTextContent(
      'A phone without a calibration file measured some spots: correction stays in the bass.',
    )
    expect(screen.getByRole('checkbox', { name: 'Use full range' })).not.toBeChecked()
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

describe('DesignStep range', () => {
  it('takes no limit in Advanced that the designer would not use', async () => {
    const user = userEvent.setup()
    const { engine } = renderStep()
    await user.click(screen.getByText('Advanced'))
    const enter = (field: HTMLElement, value: string) => {
      fireEvent.change(field, { target: { value } })
      fireEvent.blur(field)
    }

    enter(screen.getByLabelText('Boost'), '5')
    expect(engine.getState().draft.correction).toMatchObject({ boostLfDb: 5, boostHfDb: 5 })
    enter(screen.getByLabelText('Boost'), '12')
    enter(screen.getByLabelText('Cut'), '-18')
    expect(engine.getState().draft.correction).toMatchObject({
      boostLfDb: 6,
      boostHfDb: 6,
      cutDb: -12,
    })
    // The designer goes at least a tenth of the way, so 0% cannot be chosen.
    expect(screen.getByRole('slider')).toHaveAttribute('aria-valuemin', '10')
  })

  it('commits a valid custom range, validates errors and resets to automatic', async () => {
    const user = userEvent.setup()
    const engine = createMockSurveyEngine({ persist: false })
    const designCorrection = vi.fn().mockResolvedValue(undefined)
    engine.designCorrection = designCorrection
    const state: SurveyState = {
      ...engine.getState(),
      stepIndex: STEP_INDEX.strength,
      design: {
        bands: 4,
        latencyMs: 2.1,
        safetyGainDb: -3,
        maxBoostDb: 3,
        amount: 100,
        latency: 'minimum',
        abstainedHz: null,
        before: [],
        after: [],
        target: [],
      } as CorrectionDesign,
    }
    const view = render(
      <AppearanceProvider>
        <DesignStep state={state} engine={engine} />
      </AppearanceProvider>,
    )
    await user.click(screen.getByText('Advanced'))

    const from = screen.getByTestId('range-from')
    const to = screen.getByTestId('range-to')
    expect(from).toHaveValue(20)
    expect(to).toHaveValue(10000)

    fireEvent.change(to, { target: { value: '100' } })
    expect(designCorrection).not.toHaveBeenCalled()
    fireEvent.change(to, { target: { value: '1000' } })
    fireEvent.blur(to)
    expect(engine.getState().draft.correction.rangeHz).toEqual({ minHz: 20, maxHz: 1000 })
    expect(designCorrection).toHaveBeenCalledTimes(1)
    view.rerender(
      <AppearanceProvider>
        <DesignStep state={{ ...state, draft: engine.getState().draft }} engine={engine} />
      </AppearanceProvider>,
    )

    fireEvent.change(from, { target: { value: '2000' } })
    fireEvent.blur(from)
    expect(screen.getByTestId('range-error')).toHaveTextContent(
      'Range start must be below range end.',
    )
    expect(engine.getState().draft.correction.rangeHz).toEqual({ minHz: 20, maxHz: 1000 })

    fireEvent.change(from, { target: { value: '20' } })
    fireEvent.blur(from)
    view.rerender(
      <AppearanceProvider>
        <DesignStep state={{ ...state, draft: engine.getState().draft }} engine={engine} />
      </AppearanceProvider>,
    )
    await user.click(screen.getByTestId('range-reset'))
    expect(engine.getState().draft.correction.rangeHz).toBeNull()
    expect(from).toHaveValue(20)
    expect(to).toHaveValue(10000)
    expect(screen.queryByTestId('range-error')).toBeNull()
    view.rerender(
      <AppearanceProvider>
        <DesignStep state={{ ...state, draft: engine.getState().draft }} engine={engine} />
      </AppearanceProvider>,
    )
    expect(screen.getByTestId('range-reset')).toBeDisabled()
  })

  it('rejects a range wider than a phone microphone without a file', async () => {
    const user = userEvent.setup()
    const base = createDraft()
    const engine = createMockSurveyEngine({
      persist: false,
      initialDraft: createDraft({ setup: { ...base.setup, micSource: 'phone' } }),
    })
    renderStep(engine)
    await user.click(screen.getByText('Advanced'))
    const to = screen.getByTestId('range-to')
    expect(to).toHaveValue(350)
    fireEvent.change(to, { target: { value: '1000' } })
    fireEvent.blur(to)
    expect(screen.getByTestId('range-error')).toHaveTextContent(
      'Keep the range within 20–350 Hz for this microphone.',
    )
    expect(engine.getState().draft.correction.rangeHz).toBeNull()
  })
})
