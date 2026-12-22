import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import type { SurveyEngine } from '@/lib/survey'
import { RoomSurvey } from './RoomSurvey'

// The engine is the real mock survey; the test keeps a handle on it and adds a
// button that reports unsaved phone takes, the way the Setup step does.
const made = vi.hoisted(() => ({ engines: [] as SurveyEngine[] }))

vi.mock('@/lib/roomApi', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/roomApi')>()
  return {
    ...actual,
    createSurveyEngine: (options?: Parameters<typeof actual.createSurveyEngine>[0]) => {
      const engine = actual.createSurveyEngine(options)
      made.engines.push(engine)
      return engine
    },
  }
})

vi.mock('@/pages/calibrate/SurveySteps', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/pages/calibrate/SurveySteps')>()
  return {
    ...actual,
    SurveyStepBody: (props: Parameters<typeof actual.SurveyStepBody>[0]) => (
      <>
        <actual.SurveyStepBody {...props} />
        <button type="button" onClick={() => props.onPhoneTakesChange?.(true)}>
          Report phone takes
        </button>
      </>
    ),
  }
})

function renderSurvey() {
  const onExit = vi.fn()
  render(<RoomSurvey mode="new" onExit={onExit} onComplete={vi.fn()} />)
  const engine = made.engines[made.engines.length - 1]
  return { engine, onExit }
}

describe('RoomSurvey keyboard and focus', () => {
  it('ignores Escape typed in a text field', () => {
    renderSurvey()
    const field = document.createElement('input')
    document.body.append(field)
    fireEvent.keyDown(field, { key: 'Escape' })
    expect(screen.queryByRole('dialog', { name: 'Exit this measurement?' })).toBeNull()
    field.remove()
  })

  it('ignores Escape while a step is busy', () => {
    const { engine } = renderSurvey()
    vi.spyOn(engine, 'getState').mockReturnValue({
      ...engine.getState(),
      busy: 'capture',
    })
    fireEvent.keyDown(window, { key: 'Escape' })
    expect(screen.queryByRole('dialog', { name: 'Exit this measurement?' })).toBeNull()
  })

  it('opens the exit dialog on Escape otherwise', () => {
    renderSurvey()
    fireEvent.keyDown(window, { key: 'Escape' })
    expect(screen.getByRole('dialog', { name: 'Exit this measurement?' })).toBeInTheDocument()
  })

  it('asks before Exit measurement while Setup has unsaved phone takes', async () => {
    const user = userEvent.setup()
    renderSurvey()
    await user.click(screen.getByRole('button', { name: 'Report phone takes' }))
    await user.click(screen.getByRole('button', { name: 'Exit measurement' }))

    expect(
      screen.getByRole('dialog', { name: 'Leave Setup without saving the phone takes?' }),
    ).toBeInTheDocument()
  })

  it('asks before Escape while Setup has unsaved phone takes', async () => {
    const user = userEvent.setup()
    renderSurvey()
    await user.click(screen.getByRole('button', { name: 'Report phone takes' }))
    fireEvent.keyDown(window, { key: 'Escape' })

    expect(
      screen.getByRole('dialog', { name: 'Leave Setup without saving the phone takes?' }),
    ).toBeInTheDocument()
    expect(screen.queryByRole('dialog', { name: 'Exit this measurement?' })).toBeNull()
  })

  it('moves focus to the step heading when the step changes', async () => {
    const user = userEvent.setup()
    const { engine } = renderSurvey()
    // Setup opens once the devices are listed.
    await waitFor(() => expect(screen.getByTestId('survey-primary')).toBeEnabled())
    await user.click(screen.getByTestId('survey-primary'))
    expect(engine.getState().stepIndex).toBe(1)
    expect(screen.getByRole('heading', { level: 1 })).toHaveFocus()
  })
})

describe('RoomSurvey leaving Setup', () => {
  it('asks before leaving Setup with unsaved phone takes', async () => {
    const user = userEvent.setup()
    const { engine } = renderSurvey()
    expect(engine.getState().stepIndex).toBe(0)

    await user.click(screen.getByRole('button', { name: 'Report phone takes' }))
    await user.click(screen.getByTestId('survey-primary'))

    expect(
      await screen.findByRole('dialog', { name: 'Leave Setup without saving the phone takes?' }),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Stay on Setup' }))
    expect(screen.queryByRole('dialog', { name: /Leave Setup/ })).toBeNull()
    expect(engine.getState().stepIndex).toBe(0)

    await user.click(screen.getByTestId('survey-primary'))
    await user.click(await screen.findByRole('button', { name: 'Leave without saving' }))
    expect(engine.getState().stepIndex).toBe(1)
  })
})
