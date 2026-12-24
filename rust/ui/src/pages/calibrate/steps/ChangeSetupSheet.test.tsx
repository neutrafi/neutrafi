import { createMockSurveyEngine } from '@/lib/mock'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { createDraft, createInitialState, type SurveyState } from '@/lib/survey'
import { MIC_BY_DEVICE_KEY } from '@/lib/deviceHints'
import type { SavedMic } from '@/lib/micLibrary'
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

/** A file saved in the library. */
function savedFile(patch: Partial<SavedMic> = {}): SavedMic {
  return {
    id: 'umik-1',
    model: 'UMIK-1',
    serial: null,
    orientation: 0,
    sensitivityDb: null,
    range: '20–20000 Hz',
    points: 3,
    fileName: 'umik.txt',
    calibrationText: '20 0\n1000 0\n20000 3',
    addedAt: '2026-01-01T00:00:00.000Z',
    ...patch,
  }
}

/** The sheet of a survey that measures with `mic`'s file. */
function calibratedWith(mic: SavedMic): SurveyState {
  const base = sheetState()
  return {
    ...base,
    draft: {
      ...base.draft,
      micId: 'imported',
      importedMic: {
        fileName: mic.fileName,
        model: mic.model,
        serial: null,
        orientation: 0,
        pointCount: 3,
        minHz: 20,
        maxHz: 20_000,
        calibrationText: mic.calibrationText,
      },
    },
  }
}

function renderSheet(
  state: SurveyState = sheetState(),
  mics: SavedMic[] = [],
  phoneFile: SavedMic | null = null,
) {
  const engine = createMockSurveyEngine({ persist: false, initialDraft: state.draft })
  const importText = vi.fn(async () => true)
  const micImport: MicImport = {
    importing: false,
    importError: null,
    library: { mics, defaultId: null },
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
      phoneFile={phoneFile}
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
    expect(mics).toHaveTextContent('Built-in')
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

  it('keeps the measurement channels once a spot is measured', () => {
    const base = sheetState()
    const [seat, ...rest] = base.draft.points
    const points = [{ ...seat, captured: true, channels: { left: true, right: true } }, ...rest]
    const { engine } = renderSheet({ ...base, draft: { ...base.draft, points } })
    // Another choice would leave the measured spots without their recordings on resume.
    fireEvent.click(screen.getByRole('button', { name: 'Both together' }))
    fireEvent.click(screen.getByRole('button', { name: 'Done' }))
    expect(engine.getState().draft.setup.channelMode).toBe('stereo')
    expect(screen.getByText(/The channels are fixed once a spot is measured\./)).toBeInTheDocument()
  })

  it('refuses a phone that cannot record at the rate of the measured spots', () => {
    const base = sheetState({ sampleRate: 96_000 })
    const points = base.draft.points.map((point) => ({ ...point, captured: true }))
    renderSheet({ ...base, draft: { ...base.draft, points } })
    const phone = screen.getByRole('radio', { name: /Studio iPhone/ })
    expect(phone).toBeDisabled()
    expect(phone).toHaveTextContent('your spots are at 96 kHz')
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

    fireEvent.click(screen.getByRole('radio', { name: /Studio iPhone/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Done' }))

    expect(engine.getState().draft.setup.micSource).toBe('phone')
    expect(engine.getState().draft).toMatchObject({ micId: 'native', importedMic: null })
  })

  it('drops the calibration file of the old mic when another input is chosen', () => {
    const umik = savedFile()
    const { engine } = renderSheet(calibratedWith(umik), [umik])

    fireEvent.click(screen.getByRole('radio', { name: /Volt 2/ }))
    expect(screen.getByRole('radio', { name: /umik\.txt/ })).not.toBeChecked()
    fireEvent.click(screen.getByRole('button', { name: 'Done' }))

    expect(engine.getState().draft.setup.inputUid).toBe('mock-volt-2')
    expect(engine.getState().draft.micId).toBe('native')
    expect(engine.getState().draft.importedMic).toBeNull()
  })

  it('switches between two files with the same name', async () => {
    const old = savedFile({ id: 'umik-old', serial: '700-1' })
    const recalibrated = savedFile({
      id: 'umik-new',
      serial: '700-2',
      calibrationText: '20 0\n1000 0\n20000 -4',
    })
    const { importText } = renderSheet(calibratedWith(recalibrated), [old, recalibrated])
    expect(screen.getByRole('radio', { name: /700-2/ })).toBeChecked()

    fireEvent.click(screen.getByRole('radio', { name: /700-1/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Done' }))
    await waitFor(() => expect(importText).toHaveBeenCalledWith(old.calibrationText, old.fileName))
  })

  it('takes the calibration file that fits the chosen input', async () => {
    const umik = savedFile()
    const state = sheetState({ inputUid: 'mock-volt-2', input: 'Volt 2' })
    const { importText } = renderSheet(state, [umik])

    fireEvent.click(screen.getByRole('radio', { name: /^UMIK-1.*calibration file found/ }))
    expect(screen.getByRole('radio', { name: /umik\.txt/ })).toBeChecked()
    fireEvent.click(screen.getByRole('button', { name: 'Done' }))

    await waitFor(() =>
      expect(importText).toHaveBeenCalledWith(umik.calibrationText, umik.fileName),
    )
  })

  it('keeps the file of a wired microphone from a phone', async () => {
    const umik = savedFile()
    const { engine, importText, onClose } = renderSheet(calibratedWith(umik), [umik])
    fireEvent.click(screen.getByRole('radio', { name: /Volt 2/ }))
    fireEvent.click(screen.getByRole('radio', { name: /Studio iPhone.*uncalibrated phone/ }))
    expect(screen.getByRole('radio', { name: /Flat mic assumed/ })).toBeChecked()
    fireEvent.click(screen.getByRole('button', { name: 'Done' }))
    await waitFor(() => expect(onClose).toHaveBeenCalled())
    expect(importText).not.toHaveBeenCalled()
    expect(engine.getState().draft.micId).toBe('native')
    // Nobody chose "no file" for the phone.
    expect(engine.getState().draft.setup.flatMicFor).toBeUndefined()
  })

  it('shows the own file of a phone, and leaves using it to the survey', async () => {
    const file = savedFile({ id: 'phone', model: 'iPhone', fileName: 'iPhone calibration.txt' })
    const { importText, onClose } = renderSheet(sheetState(), [file], file)
    fireEvent.click(screen.getByRole('radio', { name: /Studio iPhone.*calibration file found/ }))
    expect(screen.getByRole('radio', { name: /iPhone calibration\.txt/ })).toBeChecked()
    fireEvent.click(screen.getByRole('button', { name: 'Done' }))
    await waitFor(() => expect(onClose).toHaveBeenCalled())
    expect(importText).not.toHaveBeenCalled()
  })

  it('remembers that a phone measures without a file by choice', async () => {
    const { engine, onClose } = renderSheet(sheetState({ micSource: 'phone', phoneId: 'a' }))
    fireEvent.click(screen.getByRole('radio', { name: /Flat mic assumed/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Done' }))
    await waitFor(() => expect(onClose).toHaveBeenCalled())
    expect(engine.getState().draft.setup.flatMicFor).toBe('phone:a')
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
        phoneFile={null}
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

  it('uses a file imported for the mic that was just picked', async () => {
    const saved = savedFile({ id: 'volt-file', model: 'ECM8000', fileName: 'ecm.txt' })
    const engine = createMockSurveyEngine({ persist: false })
    const props = {
      ...{ state: sheetState(), engine, onClose: vi.fn() },
      ...{ phoneName: null, phoneFile: null },
    }
    const importText = vi.fn(async () => true)
    const micImport = (mics: SavedMic[]): MicImport => ({
      importing: false,
      importError: null,
      library: { mics, defaultId: null },
      importText,
      // The hook gives the picked file to the sheet, not to the survey.
      openPicker: (choose) => choose?.(saved),
      input: null,
    })
    const view = render(<ChangeSetupSheet {...props} micImport={micImport([])} />)
    fireEvent.click(screen.getByRole('radio', { name: /Volt 2/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Import calibration file' }))
    view.rerender(<ChangeSetupSheet {...props} micImport={micImport([saved])} />)
    expect(screen.getByRole('radio', { name: /ECM8000/ })).toBeChecked()
    expect(importText).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Done' }))

    await waitFor(() => expect(props.onClose).toHaveBeenCalled())
    expect(importText).toHaveBeenCalledWith(saved.calibrationText, 'ecm.txt')
    expect(engine.getState().draft.setup.inputUid).toBe('mock-volt-2')
    expect(window.localStorage.getItem(MIC_BY_DEVICE_KEY)).toContain('volt-file')
  })
})
