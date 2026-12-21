import { createMockSurveyEngine } from '@/lib/mock'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { saveMicLibrary } from '@/lib/micLibrary'
import {
  createDraft,
  createInitialState,
  STEP_INDEX,
  type ImportedMicInfo,
  type SurveyState,
} from '@/lib/survey'
import { SurveyStepBody } from './SurveySteps'

const CALIBRATION_TEXT = '20 0\n100 1\n20000 1.5'

const importedMic: ImportedMicInfo = {
  fileName: 'test-mic.txt',
  model: 'Test Mic',
  serial: '42',
  orientation: 0,
  pointCount: 3,
  minHz: 20,
  maxHz: 20000,
}

function renderMicStep() {
  const importMic = vi.fn(async () => importedMic)
  const engine = createMockSurveyEngine({ providers: { importMic } })
  const state = { ...createInitialState(createDraft()), stepIndex: STEP_INDEX.setup }
  render(
    <AppearanceProvider>
      <SurveyStepBody state={state} engine={engine} onCancel={vi.fn()} />
    </AppearanceProvider>,
  )
  return { engine, importMic }
}

describe('survey calibration file panel', () => {
  it('offers a saved mic as a radio option and no demo mics', async () => {
    saveMicLibrary({
      mics: [
        {
          id: 'Test Mic-1',
          model: 'Test Mic',
          serial: '42',
          orientation: 0,
          sensitivityDb: null,
          range: '20 Hz – 20 kHz',
          points: 3,
          fileName: 'test-mic.txt',
          calibrationText: CALIBRATION_TEXT,
          addedAt: '2026-01-01T00:00:00.000Z',
        },
      ],
      defaultId: 'Test Mic-1',
    })

    const { importMic } = renderMicStep()

    // The pickers moved into the Change setup sheet; the card shows the variant.
    fireEvent.click(screen.getByTestId('setup-change'))
    const group = screen.getByRole('radiogroup', { name: 'Microphone calibration file' })
    expect(group).toHaveTextContent('Test Mic')
    expect(group).toHaveTextContent('test-mic.txt')
    expect(screen.getByRole('radio', { name: /No calibration file/ })).toBeInTheDocument()
    expect(screen.getByRole('radio', { name: /Test Mic/ })).toBeInTheDocument()
    expect(screen.queryByText(/Earthworks/)).not.toBeInTheDocument()
    expect(screen.queryByText('Serial match')).not.toBeInTheDocument()

    // The saved default is imported once when the step opens.
    await waitFor(() => expect(importMic).toHaveBeenCalledWith(CALIBRATION_TEXT, 'test-mic.txt'))
  })

  it('does not load a wired mic file into a phone survey', async () => {
    saveMicLibrary({
      mics: [
        {
          id: 'Test Mic-1',
          model: 'Test Mic',
          serial: '42',
          orientation: 0,
          sensitivityDb: null,
          range: '20 Hz – 20 kHz',
          points: 3,
          fileName: 'test-mic.txt',
          calibrationText: CALIBRATION_TEXT,
          addedAt: '2026-01-01T00:00:00.000Z',
        },
      ],
      defaultId: 'Test Mic-1',
    })

    const importMic = vi.fn(async () => importedMic)
    const engine = createMockSurveyEngine({ providers: { importMic } })
    const base = createInitialState(createDraft())
    const state: SurveyState = {
      ...base,
      stepIndex: STEP_INDEX.setup,
      draft: {
        ...base.draft,
        setup: { ...base.draft.setup, micSource: 'phone' },
      },
    }
    render(
      <AppearanceProvider>
        <SurveyStepBody state={state} engine={engine} onCancel={vi.fn()} />
      </AppearanceProvider>,
    )

    await new Promise((resolve) => setTimeout(resolve, 50))
    expect(importMic).not.toHaveBeenCalled()
  })
})
