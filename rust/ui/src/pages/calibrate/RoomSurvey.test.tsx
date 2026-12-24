import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ReactNode } from 'react'
import { describe, expect, it, vi } from 'vitest'
import { CorrectionProvider } from '@/hooks/useCorrection'
import * as measureApi from '@/lib/measureApi'
import { saveMockCapture } from '@/lib/mock/capture'
import {
  MIN_SPOTS,
  STEP_INDEX,
  createDraft,
  type SavedRoomProfile,
  type SurveyCapture,
  type SurveyChannel,
  type SurveyEngine,
} from '@/lib/survey'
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

vi.mock('@/lib/roomApiRoom', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/roomApiRoom')>()),
  roomAnalyzeCaptures: async () => {
    await new Promise((resolve) => setTimeout(resolve, 5))
    throw new Error('The analysis failed.')
  },
}))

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

const wrapper = ({ children }: { children: ReactNode }) => (
  <CorrectionProvider enabled onEnabledChange={() => {}}>
    {children}
  </CorrectionProvider>
)

function renderSurvey() {
  const onExit = vi.fn()
  render(<RoomSurvey mode="new" onExit={onExit} onComplete={vi.fn()} />, { wrapper })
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

  it('offers no draft for the demo room', async () => {
    const user = userEvent.setup()
    const { engine, onExit } = renderSurvey()
    vi.spyOn(engine, 'getState').mockReturnValue({ ...engine.getState(), demo: true })
    await user.click(screen.getByRole('button', { name: 'Exit measurement' }))
    expect(screen.getByText('Nothing saved')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Keep draft and exit' })).toBeNull()
    await user.click(screen.getByRole('button', { name: 'Exit demo' }))
    expect(onExit).toHaveBeenCalledWith(false)
  })

  it.each([
    ['', null],
    [' while it is checked', 'verify' as const],
  ])('leaves a saved filter%s without asking what to keep', async (_, busy) => {
    const user = userEvent.setup()
    const { engine } = renderSurvey()
    const finish = vi.spyOn(engine, 'finish').mockImplementation(() => {})
    vi.spyOn(engine, 'getState').mockReturnValue({
      ...engine.getState(),
      stepIndex: STEP_INDEX.apply,
      savedProfile: { name: 'Studio room' } as SavedRoomProfile,
      busy,
    })
    await user.click(screen.getByRole('button', { name: 'Exit measurement' }))
    expect(finish).toHaveBeenCalledOnce()
    expect(screen.queryByRole('dialog', { name: 'Exit this measurement?' })).toBeNull()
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

function recording(surveyId: string, pointId: string, channel: SurveyChannel): SurveyCapture {
  return {
    handle: `${surveyId}/${pointId}/${channel}`,
    pointId,
    label: pointId,
    channel,
    sampleRate: 48_000,
    preview: [],
    peakDb: null,
    levelDb: null,
    directDelayMs: null,
    snrDb: null,
    rt60S: null,
    driftPpm: null,
    driftWarning: null,
    clipped: false,
  }
}

describe('RoomSurvey devices', () => {
  it('gives the devices their sample rates back when it closes, not before', () => {
    const release = vi.spyOn(measureApi, 'releaseMeasureDevices')
    const { unmount } = render(<RoomSurvey mode="new" onExit={vi.fn()} onComplete={vi.fn()} />, {
      wrapper,
    })
    expect(release).not.toHaveBeenCalled()
    unmount()
    expect(release).toHaveBeenCalledTimes(1)
  })
})

describe('RoomSurvey results', () => {
  it('stops after a failed analysis and tries again only when asked', async () => {
    const user = userEvent.setup()
    const base = createDraft({ step: 'results' })
    const points = base.points.map((point, index) =>
      index < MIN_SPOTS
        ? { ...point, captured: true, channels: { left: true, right: true } }
        : point,
    )
    for (const point of points.slice(0, MIN_SPOTS)) {
      for (const channel of ['left', 'right'] as const) {
        saveMockCapture(base.id, recording(base.id, point.id, channel))
      }
    }
    render(
      <RoomSurvey
        mode="refine"
        refine={{ profileId: 'room-1' }}
        initialDraft={{ ...base, points }}
        onExit={vi.fn()}
        onComplete={vi.fn()}
      />,
      { wrapper },
    )
    const engine = made.engines[made.engines.length - 1]
    await waitFor(() => expect(engine.getState().draft.points[0].restored).toBe(true))
    const analyze = vi.spyOn(engine, 'analyze')
    act(() => engine.finishEarly())
    expect(engine.getState().stepIndex).toBe(STEP_INDEX.results)

    expect(await screen.findByRole('alert')).toHaveTextContent('The analysis failed.')
    const runs = analyze.mock.calls.length
    await act(() => new Promise((resolve) => setTimeout(resolve, 100)))
    expect(analyze.mock.calls.length).toBe(runs)
    expect(screen.queryByText('Analysing the spots…')).toBeNull()

    const again = screen.getByRole('button', { name: 'Try again' })
    await user.click(again)
    await waitFor(() => expect(analyze.mock.calls.length).toBe(runs + 1))
  })
})
