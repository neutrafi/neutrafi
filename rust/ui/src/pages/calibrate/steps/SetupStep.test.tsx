import { createMockSurveyEngine } from '@/lib/mock'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  createDraft,
  createInitialState,
  STEP_INDEX,
  type ImportedMicInfo,
  type SurveyDraft,
  type SurveyState,
} from '@/lib/survey'
import { saveMicLibrary } from '@/lib/micLibrary'
import { MIC_BY_DEVICE_KEY } from '@/lib/deviceHints'
import * as hostApi from '@/lib/hostApi'
import { SetupStep, micRow } from './SetupStep'

const importedMic: ImportedMicInfo = {
  fileName: 'umik-700-1234.txt',
  model: 'UMIK-1',
  serial: '700-1234',
  orientation: 90,
  pointCount: 5,
  minHz: 20,
  maxHz: 20000,
}

function setupState(
  draftPatch: Partial<SurveyDraft> = {},
  setupPatch: Partial<SurveyDraft['setup']> = {},
): SurveyState {
  const base = createInitialState(createDraft())
  return {
    ...base,
    stepIndex: STEP_INDEX.setup,
    draft: {
      ...base.draft,
      ...draftPatch,
      setup: { ...base.draft.setup, ...setupPatch },
    },
  }
}

function renderSetup(state: SurveyState) {
  const importMic = vi.fn(async () => importedMic)
  const engine = createMockSurveyEngine({ providers: { importMic }, persist: false })
  render(<SetupStep state={state} engine={engine} />)
  return { engine, importMic }
}

beforeEach(() => {
  saveMicLibrary({ mics: [], defaultId: null })
  window.localStorage.removeItem(MIC_BY_DEVICE_KEY)
})

describe('Confirm your setup', () => {
  it('fills the Microphone, Output, Channels and Timing rows from the detected devices', () => {
    renderSetup(setupState({}, { timing: 'acoustic' }))

    const mic = screen.getByTestId('setup-row-microphone')
    expect(mic).toHaveTextContent('Microphone')
    expect(mic).toHaveTextContent('UMIK-1')

    const output = screen.getByTestId('setup-row-output')
    expect(output).toHaveTextContent('Output')
    expect(output).toHaveTextContent('Speakers on outputs 1 and 2')

    const channels = screen.getByTestId('setup-row-channels')
    expect(channels).toHaveTextContent('Left and right')
    expect(channels).toHaveTextContent('Each speaker is measured on its own')

    const timing = screen.getByTestId('setup-row-timing')
    expect(timing).toHaveTextContent('Automatic (acoustic)')
    expect(timing).toHaveTextContent(
      'Each sweep is lined up by its own sound. Arrival times need a loopback cable.',
    )
  })

  it.each([
    ['a one-channel microphone cannot use the cable', { inputChannels: 1 }, 'Automatic (acoustic)'],
    ['a second input channel can', { inputChannels: 2 }, 'Loopback cable'],
    [
      'the phone has its own clicks',
      { micSource: 'phone' as const, inputChannels: 2 },
      'A click before and after each sweep keeps the phone in time.',
    ],
  ])('shows the timing that is used: %s', (_, patch, text) => {
    renderSetup(setupState({}, { timing: 'loopback', ...patch }))
    expect(screen.getByTestId('setup-row-timing')).toHaveTextContent(text)
  })

  it('names only the steps Windows has when microphone access is denied', async () => {
    const host = vi.spyOn(hostApi, 'hostPermissions').mockResolvedValue({
      microphone: 'denied',
      systemAudio: 'unsupported',
      platform: 'windows',
      canOpenSettings: true,
      liveCorrection: true,
      roomMeasurement: true,
      bitPerfect: false,
    })
    renderSetup({ ...setupState(), permission: 'denied' })
    expect(await screen.findByRole('button', { name: 'Open Settings' })).toBeInTheDocument()
    expect(
      screen.getByText(
        'Open Settings › Privacy & security › Microphone, let desktop apps access the microphone, then choose Refresh devices.',
      ),
    ).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Refresh devices' })).toBeEnabled()
    host.mockRestore()
  })

  it('names the found calibration for a known USB mic with a saved file', () => {
    renderSetup(setupState({ micId: 'imported', importedMic, orientation: 90 }))

    const mic = screen.getByTestId('setup-row-microphone')
    expect(mic).toHaveTextContent('Calibration for serial 700-1234 found')
    expect(screen.getByTestId('survey-mic-imported')).toHaveTextContent('UMIK-1')
    // The file details carry the orientation and the mismatch note.
    expect(screen.getByTestId('mic-file-details')).toHaveTextContent('File says 90°')
    expect(screen.getByRole('group', { name: 'Microphone orientation' })).toBeInTheDocument()
  })

  it('offers a file upload and an uncalibrated opt-out for a mic without a file', () => {
    const volt = { input: 'Volt 2', inputUid: 'mock-volt-2', inputChannels: 2 }
    const { engine } = renderSetup(setupState({}, volt))

    const mic = screen.getByTestId('setup-row-microphone')
    expect(mic).toHaveTextContent('Volt 2')
    expect(mic).toHaveTextContent(
      'Unknown mic · upload a calibration file or continue uncalibrated',
    )
    expect(mic).toHaveTextContent('Without a file the mic is assumed flat.')
    expect(screen.getByRole('button', { name: 'Upload calibration file' })).toBeEnabled()
    expect(screen.getByRole('button', { name: 'Continue uncalibrated' })).toBeEnabled()

    fireEvent.click(screen.getByRole('button', { name: 'Continue uncalibrated' }))
    const { flatMicFor } = engine.getState().draft.setup
    cleanup()
    renderSetup(setupState({}, { ...volt, flatMicFor }))
    expect(screen.getByTestId('setup-row-microphone')).toHaveTextContent('Flat mic assumed')
    expect(
      screen.queryByRole('button', { name: 'Upload calibration file' }),
    ).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Continue uncalibrated' })).not.toBeInTheDocument()
  })

  it('shows the uncalibrated phone variant for a phone microphone', () => {
    renderSetup(setupState({}, { micSource: 'phone' }))

    const mic = screen.getByTestId('setup-row-microphone')
    expect(mic).toHaveTextContent('Uncalibrated phone')
    expect(mic).toHaveTextContent(
      'Correction covers the bass, 20–350 Hz. You can choose full range later.',
    )
    expect(
      screen.queryByRole('button', { name: 'Upload calibration file' }),
    ).not.toBeInTheDocument()
  })

  it('says room measurement is unavailable instead of waiting for microphone access', () => {
    const state = setupState()
    const engine = createMockSurveyEngine({ persist: false })
    render(<SetupStep state={state} engine={engine} measurementAvailable={false} />)
    expect(screen.getByText(/Room measurement is not available on this system/)).toBeInTheDocument()
    expect(screen.queryByTestId('permission-status')).not.toBeInTheDocument()
  })

  it('shows the What happens next card and the seat notice', () => {
    renderSetup(setupState())

    expect(screen.getByRole('heading', { name: 'What happens next' })).toBeInTheDocument()
    expect(screen.getByText('4 steps')).toBeInTheDocument()
    for (const title of [
      'Find your speakers',
      'Set your levels',
      'Measure around your seat',
      'Choose a target and listen',
    ]) {
      expect(screen.getByText(title)).toBeInTheDocument()
    }
    expect(screen.getByText('From Set your levels on, sit at your main seat.')).toBeInTheDocument()
  })

  it('keeps the timing reference under the Advanced disclosure', () => {
    const { engine } = renderSetup(setupState({}, { timing: 'acoustic', timingTested: false }))

    expect(screen.getByText('Advanced · Use a loopback cable for timing')).toBeInTheDocument()
    const select = screen.getByLabelText('Timing reference')
    fireEvent.change(select, { target: { value: 'loopback' } })
    expect(engine.getState().draft.setup.timing).toBe('loopback')
    expect(engine.getState().draft.setup.timingTested).toBe(false)
  })
})

describe('micRow', () => {
  const base = {
    micSource: 'phone' as const,
    deviceName: null,
    knownMic: null,
    activeFile: null,
    phoneName: 'iPhone 15 Pro',
  }

  it('reads an approved phone model as compensated', () => {
    const row = micRow({ ...base, phoneApproved: true })
    expect(row.name).toBe('iPhone 15 Pro')
    expect(row.detail).toBe('Approved model · built-in compensation')
    expect(row.tone).toBe('live')
    expect(row.body).toBe('Neutrafi has measured this phone model and corrects for it.')
    expect(row.offersUpload).toBe(false)
  })

  it('reads a phone without a compensation entry as uncalibrated', () => {
    const row = micRow({ ...base, phoneName: 'Pixel 6a', phoneApproved: false })
    expect(row.name).toBe('Pixel 6a')
    expect(row.detail).toBe('Uncalibrated phone')
    expect(row.tone).toBe('warn')
  })

  it('reads an active file without a serial as found', () => {
    const row = micRow({
      micSource: 'device',
      deviceName: 'UMIK-1',
      knownMic: { id: 'umik-1', label: 'miniDSP UMIK-1' },
      activeFile: { serial: null },
      phoneName: null,
      phoneApproved: false,
    })
    expect(row.detail).toBe('Calibration file found')
    expect(row.tone).toBe('live')
    expect(row.offersUpload).toBe(false)
  })

  it('reads a known mic without a file as needing a file or an opt-out', () => {
    const row = micRow({
      micSource: 'device',
      deviceName: 'UMIK-1',
      knownMic: { id: 'umik-1', label: 'miniDSP UMIK-1' },
      activeFile: null,
      phoneName: null,
      phoneApproved: false,
    })
    expect(row.detail).toBe(
      'No calibration file · upload a calibration file or continue uncalibrated',
    )
    expect(row.body).toBe('Without a file the mic is assumed flat.')
    expect(row.offersUpload).toBe(true)
  })
})
