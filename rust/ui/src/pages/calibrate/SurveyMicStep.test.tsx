import { createMockSurveyEngine } from '@/lib/mock'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { useSyncExternalStore } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { ApiError } from '@/lib/api'
import { loadMicByDevice, MIC_BY_DEVICE_KEY } from '@/lib/deviceHints'
import { loadMicLibrary, saveMicLibrary } from '@/lib/micLibrary'
import {
  createDraft,
  createInitialState,
  STEP_INDEX,
  type ImportedMicInfo,
  type SurveyEngine,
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

function renderMicStep(inputUid: string) {
  const importMic = vi.fn(async () => importedMic)
  const engine = createMockSurveyEngine({ providers: { importMic } })
  const base = createDraft()
  const draft = { ...base, setup: { ...base.setup, inputUid } }
  const state = { ...createInitialState(draft), stepIndex: STEP_INDEX.setup }
  render(
    <AppearanceProvider>
      <SurveyStepBody state={state} engine={engine} onCancel={vi.fn()} />
    </AppearanceProvider>,
  )
  return { engine, importMic }
}

/** The setup step of a running survey, which follows every change of its state. */
function LiveStep({ engine }: { engine: SurveyEngine }) {
  const state = useSyncExternalStore(engine.subscribe, engine.getState)
  return (
    <AppearanceProvider>
      <SurveyStepBody state={state} engine={engine} onCancel={vi.fn()} />
    </AppearanceProvider>
  )
}

afterEach(() => window.localStorage.removeItem(MIC_BY_DEVICE_KEY))

describe('survey calibration file panel', () => {
  it('keeps the choice to measure without a file, also after leaving the step', async () => {
    const calibrationText = CALIBRATION_TEXT
    const saved = { ...importedMic, sensitivityDb: null, range: '20 Hz – 20 kHz', points: 3 }
    const mic = { ...saved, id: 'mic-1', calibrationText, addedAt: '2026-01-01T00:00:00.000Z' }
    saveMicLibrary({ mics: [mic], defaultId: mic.id })
    // A resumed survey that already has the file.
    const draft = { ...createDraft(), micId: 'imported' as const }
    const engine = createMockSurveyEngine({
      persist: false,
      initialDraft: { ...draft, importedMic: { ...importedMic, calibrationText } },
      providers: { importMic: async () => ({ ...importedMic, calibrationText }) },
    })
    const settled = () => new Promise((resolve) => setTimeout(resolve, 50))
    const first = render(<LiveStep engine={engine} />)
    fireEvent.click(screen.getByTestId('setup-change'))
    fireEvent.click(screen.getByRole('radio', { name: /No calibration file/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Done' }))
    await settled()
    expect(engine.getState().draft.micId).toBe('native')

    first.unmount()
    render(<LiveStep engine={engine} />)
    await settled()
    expect(engine.getState().draft.micId).toBe('native')
    expect(screen.getByTestId('setup-row-microphone')).toHaveTextContent('Flat mic assumed')
  })

  it('says beside the file why it was refused', async () => {
    saveMicLibrary({ mics: [], defaultId: null })
    const cause = { code: 'room.mic.line', line: 1, message: 'the file is marked as inverted.' }
    const engine = createMockSurveyEngine({
      persist: false,
      initialDraft: createDraft(),
      providers: { importMic: () => Promise.reject(new ApiError(cause)) },
    })
    render(<LiveStep engine={engine} />)
    fireEvent.change(screen.getByTestId('survey-mic-file'), {
      target: { files: [new File(['# Inverted\n20 0\n1000 1'], 'mic.txt')] },
    })
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'That file could not be used as a microphone calibration: line 1: the file is marked as inverted.',
    )
    // One message, not a second one in the survey's own notice.
    expect(engine.getState().error).toBeNull()
  })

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

    const { importMic } = renderMicStep('mock-volt-2')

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

  it('keeps the default file away from a USB mic it does not belong to', async () => {
    const mic = {
      ...{ id: 'ecm', model: 'ECM8000', serial: null, orientation: 0 as const },
      ...{ sensitivityDb: null, range: '20 Hz – 20 kHz', points: 3, fileName: 'ecm.txt' },
      ...{ calibrationText: CALIBRATION_TEXT, addedAt: '2026-01-01T00:00:00.000Z' },
    }
    saveMicLibrary({ mics: [mic], defaultId: mic.id })
    const { importMic } = renderMicStep('mock-umik-1')
    await new Promise((resolve) => setTimeout(resolve, 50))
    expect(importMic).not.toHaveBeenCalled()
    expect(screen.getByRole('button', { name: 'Upload calibration file' })).toBeEnabled()
  })

  it('remembers an uploaded file for the mic it was chosen for', async () => {
    saveMicLibrary({ mics: [], defaultId: null })
    const base = createDraft()
    const engine = createMockSurveyEngine({
      persist: false,
      initialDraft: { ...base, setup: { ...base.setup, inputUid: 'mock-umik-1' } },
      providers: { importMic: async () => importedMic },
    })
    render(<LiveStep engine={engine} />)
    fireEvent.click(screen.getByRole('button', { name: 'Upload calibration file' }))
    fireEvent.change(screen.getByTestId('survey-mic-file'), {
      target: { files: [new File([CALIBRATION_TEXT], 'test-mic.txt')] },
    })
    await waitFor(() => expect(loadMicByDevice()['mock-umik-1']).toBe(loadMicLibrary().mics[0]?.id))
    expect(loadMicLibrary().mics).toHaveLength(1)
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
