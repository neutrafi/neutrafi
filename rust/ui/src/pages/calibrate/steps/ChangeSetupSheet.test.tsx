import { createMockSurveyEngine } from '@/lib/mock'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { createDraft, createInitialState, type SurveyState } from '@/lib/survey'
import { MIC_BY_DEVICE_KEY } from '@/lib/deviceHints'
import type { MicImport } from './MicStep'
import { ChangeSetupSheet } from './ChangeSetupSheet'

function sheetState(setupPatch: Partial<SurveyState['draft']['setup']> = {}): SurveyState {
  const base = createInitialState(createDraft())
  return {
    ...base,
    draft: {
      ...base.draft,
      setup: { ...base.draft.setup, outputChannels: 6, ...setupPatch },
    },
  }
}

function renderSheet(state: SurveyState = sheetState()) {
  const engine = createMockSurveyEngine({ persist: false })
  const importText = vi.fn(async () => true)
  const micImport: MicImport = {
    importing: false,
    importError: null,
    library: { mics: [], defaultId: null },
    importText,
    openPicker: vi.fn(),
    input: null,
  }
  const onClose = vi.fn()
  render(
    <ChangeSetupSheet
      state={state}
      engine={engine}
      micImport={micImport}
      phoneName="Studio iPhone"
      onClose={onClose}
    />,
  )
  return { engine, importText, onClose }
}

describe('Change setup', () => {
  it('shows the pickers behind one sheet', () => {
    renderSheet()
    expect(screen.getByRole('heading', { name: 'Change setup' })).toBeInTheDocument()
    expect(screen.getByText('Pick what Neutrafi uses for this measurement.')).toBeInTheDocument()

    const mics = screen.getByRole('radiogroup', { name: 'Measurement microphone' })
    expect(mics).toHaveTextContent('UMIK-1')
    expect(mics).toHaveTextContent('USB · flat mic assumed')
    expect(mics).toHaveTextContent('Built-in microphone')
    expect(mics).toHaveTextContent('Built in')
    expect(mics).toHaveTextContent('Studio iPhone')
    expect(mics).toHaveTextContent('Neutrafi Remote · uncalibrated phone')

    const files = screen.getByRole('radiogroup', { name: 'Microphone calibration file' })
    expect(files).toHaveTextContent('No calibration file · Flat mic assumed')

    expect(screen.getByLabelText('Speakers')).toHaveValue('0')
    expect(screen.getByRole('option', { name: 'Outputs 1 and 2' })).toBeInTheDocument()
    expect(screen.getByRole('option', { name: 'Outputs 5 and 6' })).toBeInTheDocument()
    expect(screen.getByRole('group', { name: 'Measurement channels' })).toBeInTheDocument()
    expect(screen.getByRole('group', { name: 'Timing reference' })).toHaveTextContent(
      'Automatic (acoustic)',
    )
    expect(screen.getByLabelText('Name')).toHaveValue('Studio room')
    expect(screen.getByLabelText('Seat')).toHaveValue('Main seat')
    expect(screen.getByRole('button', { name: 'Cancel' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Done' })).toBeInTheDocument()
  })

  it('applies the buffered picks on Done', () => {
    const { engine, onClose } = renderSheet()

    fireEvent.click(screen.getByRole('radio', { name: /Volt 2/ }))
    fireEvent.change(screen.getByLabelText('Speakers'), { target: { value: '2' } })
    fireEvent.click(screen.getByRole('button', { name: 'Both together' }))
    fireEvent.click(screen.getByRole('button', { name: 'Done' }))

    const setup = engine.getState().draft.setup
    expect(setup.inputUid).toBe('mock-volt-2')
    expect(setup.outputPair).toBe(2)
    expect(setup.channelMode).toBe('both')
    expect(onClose).toHaveBeenCalled()
  })

  it('drops the calibration file when the phone becomes the mic', () => {
    const base = sheetState()
    const imported = {
      ...base,
      draft: {
        ...base.draft,
        micId: 'imported' as const,
        importedMic: {
          fileName: 'umik.txt',
          model: 'UMIK-1',
          serial: null,
          orientation: 0 as const,
          pointCount: 3,
          minHz: 20,
          maxHz: 20000,
        },
      },
    }
    const { engine } = renderSheet(imported)
    const setMic = vi.spyOn(engine, 'setMic')

    fireEvent.click(screen.getByRole('radio', { name: /Studio iPhone/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Done' }))

    expect(engine.getState().draft.setup.micSource).toBe('phone')
    expect(setMic).toHaveBeenCalledWith('native', imported.draft.orientation)
  })

  it('discards the picks on Cancel', () => {
    const { engine, onClose } = renderSheet()

    fireEvent.click(screen.getByRole('radio', { name: /Volt 2/ }))
    fireEvent.change(screen.getByLabelText('Speakers'), { target: { value: '2' } })
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))

    const setup = engine.getState().draft.setup
    expect(setup.inputUid).toBe('mock-umik-1')
    expect(setup.outputPair).toBe(0)
    expect(onClose).toHaveBeenCalled()
  })

  it('imports the picked calibration file on Done', async () => {
    const saved = {
      id: 'Test Mic-1',
      model: 'Test Mic',
      serial: '42',
      orientation: 0 as const,
      sensitivityDb: null,
      range: '20 Hz – 20 kHz',
      points: 3,
      fileName: 'test-mic.txt',
      calibrationText: '20 0\n100 1\n20000 1.5',
      addedAt: '2026-01-01T00:00:00.000Z',
    }
    const engine = createMockSurveyEngine({ persist: false })
    const importText = vi.fn(async () => true)
    const micImport: MicImport = {
      importing: false,
      importError: null,
      library: { mics: [saved], defaultId: saved.id },
      importText,
      openPicker: vi.fn(),
      input: null,
    }
    render(
      <ChangeSetupSheet
        state={sheetState()}
        engine={engine}
        micImport={micImport}
        phoneName={null}
        onClose={vi.fn()}
      />,
    )

    fireEvent.click(screen.getByRole('radio', { name: /Test Mic/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Done' }))

    await waitFor(() =>
      expect(importText).toHaveBeenCalledWith(saved.calibrationText, saved.fileName),
    )
    await waitFor(() => expect(window.localStorage.getItem(MIC_BY_DEVICE_KEY)).toContain(saved.id))
  })
})
