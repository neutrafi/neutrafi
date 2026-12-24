import { buildAnalysis, createMockSurveyEngine } from '@/lib/mock'
import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { AnalysisStep } from './AnalysisStep'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { createDraft, createInitialState, STEP_INDEX, type SurveyState } from '@/lib/survey'

function draftWithSpots(count = 5) {
  const draft = createDraft()
  return {
    ...draft,
    points: draft.points.map((point, index) => ({ ...point, captured: index < count })),
  }
}

function analysisState(patch: Partial<SurveyState> = {}): {
  state: SurveyState
  engine: ReturnType<typeof createMockSurveyEngine>
} {
  const draft = draftWithSpots()
  const engine = createMockSurveyEngine({ persist: false, initialDraft: draft })
  const state: SurveyState = {
    ...createInitialState(draft),
    stepIndex: STEP_INDEX.results,
    analysis: { ...buildAnalysis(draft), levelMatchDb: null, delayMatchMs: null },
    ...patch,
  }
  return { state, engine }
}

describe('AnalysisStep', () => {
  it('shows the board copy and dashes where the analysis has no value', () => {
    const { state, engine } = analysisState()
    render(
      <AppearanceProvider>
        <AnalysisStep state={state} engine={engine} />
      </AppearanceProvider>,
    )
    expect(screen.getByText('5 of 5 included')).toBeInTheDocument()
    expect(screen.getByText('Response at your spots')).toBeInTheDocument()
    expect(screen.getByText('1/6 octave smoothing')).toBeInTheDocument()
    expect(screen.getByText('Room modes')).toBeInTheDocument()
    expect(
      screen.getByText('Peaks are corrected first. Narrow dips are left alone.'),
    ).toBeInTheDocument()
    expect(screen.getByText('RT60 (500 Hz–2 kHz)')).toBeInTheDocument()
    expect(screen.getByText('Arrival difference')).toBeInTheDocument()
    expect(screen.getByText('Level difference')).toBeInTheDocument()
    expect(screen.getAllByText('—').length).toBeGreaterThanOrEqual(2)
    expect(screen.getByText('5 of 5 included')).toBeInTheDocument()
    expect(screen.getByText('Spot 1 · seat')).toBeInTheDocument()
    expect(screen.getByTestId('spot-row-p4')).toHaveTextContent('Spot 5')
    expect(screen.getByText('Unticked spots are left out of the average.')).toBeInTheDocument()
  })

  it('formats room mode and RT60 band frequencies', () => {
    const draft = draftWithSpots()
    const base = buildAnalysis(draft)
    const { state, engine } = analysisState({
      analysis: {
        ...base,
        modes: [{ hz: 105.57062305369517, gainDb: 3.2, q: 4 }],
        room: {
          analysisId: 'analysis-test',
          kind: 'simulated',
          source: 'test',
          sampleRate: 48_000,
          directDelaySamples: null,
          directDelayMs: null,
          direct: null,
          snrDb: null,
          rt60: null,
          rt60Bands: [{ centerHz: 1000.4, t20S: null, t30S: null, rt60S: 0.31 }],
          magnitude: [],
          modes: [],
          irAvailable: false,
          notes: [],
        },
      },
    })
    render(
      <AppearanceProvider>
        <AnalysisStep state={state} engine={engine} />
      </AppearanceProvider>,
    )
    expect(screen.getByText(/106 Hz/)).toBeInTheDocument()
    expect(screen.getByText(/1\.0 kHz/)).toBeInTheDocument()
    expect(screen.queryByText(/105\.570623/)).not.toBeInTheDocument()
  })

  it('shows each spot and the spread across spots', () => {
    const { state, engine } = analysisState()
    render(
      <AppearanceProvider>
        <AnalysisStep state={state} engine={engine} />
      </AppearanceProvider>,
    )
    expect(screen.getByText('Each spot')).toBeInTheDocument()
    expect(screen.getByText('Spread across spots')).toBeInTheDocument()
  })

  it('reads the arrival and level differences from the analysis', () => {
    const draft = draftWithSpots()
    const { state, engine } = analysisState({
      analysis: {
        ...buildAnalysis(draft),
        levelMatchDb: -0.8,
        delayMatchMs: -0.12,
      },
    })
    render(
      <AppearanceProvider>
        <AnalysisStep state={state} engine={engine} />
      </AppearanceProvider>,
    )
    expect(screen.getByText('Right 0.12 ms later')).toBeInTheDocument()
    expect(screen.getByText('Right +0.8 dB')).toBeInTheDocument()
  })

  it('excludes a spot at the person’s choice and undoes it', async () => {
    const user = userEvent.setup()
    const { state, engine } = analysisState()
    const togglePoint = vi.spyOn(engine, 'togglePoint')
    const { rerender } = render(
      <AppearanceProvider>
        <AnalysisStep state={state} engine={engine} />
      </AppearanceProvider>,
    )
    await user.click(screen.getByRole('checkbox', { name: 'Include spot 2' }))
    expect(togglePoint).toHaveBeenCalledWith('p1')

    const excluded = {
      ...state.draft,
      points: state.draft.points.map((point) =>
        point.id === 'p1' ? { ...point, active: false } : point,
      ),
    }
    rerender(
      <AppearanceProvider>
        <AnalysisStep state={{ ...state, draft: excluded }} engine={engine} />
      </AppearanceProvider>,
    )
    expect(screen.getByText('Spot 2 left out. Average updated.')).toBeInTheDocument()
    expect(screen.getByText('4 of 5 included')).toBeInTheDocument()
    expect(screen.getByText(/Average of 4 spots\./)).toBeInTheDocument()
    expect(screen.getByTestId('spot-row-p1')).toHaveTextContent('Spot 2')

    await user.click(screen.getByRole('button', { name: 'Undo' }))
    expect(togglePoint).toHaveBeenCalledWith('p1')
    expect(togglePoint).toHaveBeenCalledTimes(2)
    expect(screen.queryByText('Spot 2 left out. Average updated.')).not.toBeInTheDocument()
  })
})
