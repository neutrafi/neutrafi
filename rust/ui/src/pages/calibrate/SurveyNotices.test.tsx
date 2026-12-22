import { createMockSurveyEngine, resetMockBackend } from '@/lib/mock'
import { mockState } from '@/lib/mock/mockState'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { useSyncExternalStore } from 'react'
import { beforeEach, describe, expect, it } from 'vitest'
import { loadMicByDevice, rememberMicForDevice } from '@/lib/deviceHints'
import { addMic, loadMicLibrary, PHONE_FILE_HEADER, saveMicLibrary } from '@/lib/micLibrary'
import { createDraft, STEP_INDEX, type SurveyDraft, type SurveyEngine } from '@/lib/survey'
import { SurveyNotices } from './SurveyNotices'

const FILE = '20 0\n1000 0\n20000 1.5'

function Notices({ engine }: { engine: SurveyEngine }) {
  const state = useSyncExternalStore(engine.subscribe, engine.getState)
  return <SurveyNotices state={state} engine={engine} phoneNotice={null} />
}

/** A survey at the first spot, or at `patch.step`. */
function surveyWith(setupPatch: Partial<SurveyDraft['setup']>, patch: Partial<SurveyDraft> = {}) {
  const base = createDraft()
  const setup = { ...base.setup, ...setupPatch }
  const engine = createMockSurveyEngine({
    persist: false,
    initialDraft: { ...base, step: 'measure', ...patch, setup },
    providers: {
      importMic: async (calibrationText, fileName) => ({
        ...{ fileName, calibrationText, model: 'ECM8000', serial: null, orientation: 0 as const },
        ...{ pointCount: 3, minHz: 20, maxHz: 20_000 },
      }),
    },
  })
  engine.resumeSurvey()
  return engine
}

/** A survey whose UMIK-1 was just replaced by the Volt 2. */
function replaced() {
  const engine = surveyWith({ input: 'UMIK-1', inputUid: 'mock-umik-1' })
  engine.setInput('mock-volt-2')
  render(<Notices engine={engine} />)
  return engine
}

/** Saves a calibration made in the app with the phone `phoneId`, called `model`. */
function savePhoneFile(phoneId: string, model: string) {
  const entry = { model, phoneId, serial: null, orientation: null, sensitivityDb: null }
  const file = { range: '100–1000 Hz', points: 2, fileName: `${model} calibration.txt` }
  addMic({ ...entry, ...file, calibrationText: `${PHONE_FILE_HEADER}\n* ${phoneId}\n100 1\n` })
}

const pairedPhone = (id: string, label: string) => ({
  ...{ id, label, connected: true },
  pairedAt: '2026-01-01T00:00:00Z',
})

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 20)))

describe('the notice for a replaced microphone', () => {
  beforeEach(() => {
    localStorage.clear()
    saveMicLibrary({ mics: [], defaultId: null })
  })

  it('asks for its calibration file and takes an uploaded one', async () => {
    const engine = replaced()
    expect(screen.getByTestId('replacement-mic-file')).toHaveTextContent(
      'Volt 2 needs its own calibration file. Measuring is paused until you choose.',
    )
    fireEvent.change(screen.getByTestId('survey-mic-file'), {
      target: { files: [new File([FILE], 'ecm.txt')] },
    })
    await waitFor(() => expect(screen.queryByTestId('replacement-mic-file')).toBeNull())
    expect(engine.getState().draft.importedMic?.fileName).toBe('ecm.txt')
    expect(loadMicByDevice()['mock-volt-2']).toBe(loadMicLibrary().mics[0].id)
  })

  it('offers the file used with it before, and does not apply it unasked', async () => {
    const entry = { model: 'ECM8000', serial: null, orientation: 0 as const, sensitivityDb: null }
    const file = { range: '20–20000 Hz', points: 3, fileName: 'ecm.txt', calibrationText: FILE }
    const { mics } = addMic({ ...entry, ...file })
    rememberMicForDevice('mock-volt-2', mics[0].id)
    const engine = replaced()
    await new Promise((resolve) => setTimeout(resolve, 20))
    expect(engine.getState().draft.importedMic).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Use ecm.txt' }))
    await waitFor(() => expect(screen.queryByTestId('replacement-mic-file')).toBeNull())
    expect(engine.getState().draft.importedMic?.fileName).toBe('ecm.txt')
  })

  it('goes on without a file when told to', () => {
    const engine = replaced()
    fireEvent.click(screen.getByRole('button', { name: 'Continue uncalibrated' }))
    expect(screen.queryByTestId('replacement-mic-file')).toBeNull()
    expect(engine.getState().draft.setup.flatMicFor).toBe('mock-volt-2')
  })

  it('then sends the person to the level check', () => {
    const engine = replaced()
    expect(screen.queryByTestId('replacement-mic-level')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Continue uncalibrated' }))
    expect(screen.getByTestId('replacement-mic-level')).toHaveTextContent(
      'The new microphone needs its own level check. Measuring is paused until you run it.',
    )
    fireEvent.click(screen.getByRole('button', { name: 'Check the level' }))
    expect(engine.getState().stepIndex).toBe(STEP_INDEX.levels)
    expect(screen.queryByTestId('replacement-mic-level')).toBeNull()
  })
})

describe('the calibration file of a phone', () => {
  beforeEach(() => {
    localStorage.clear()
    resetMockBackend()
    saveMicLibrary({ mics: [], defaultId: null })
    mockState.remoteDevices = [pairedPhone('a', 'Phone A'), pairedPhone('b', 'Phone B')]
  })

  it('is the one made with the phone that takes over', async () => {
    savePhoneFile('a', 'Phone A')
    savePhoneFile('b', 'Phone B')
    const engine = surveyWith({ micSource: 'phone', phoneId: 'a' })
    render(<Notices engine={engine} />)
    const file = () => engine.getState().draft.importedMic?.fileName
    await waitFor(() => expect(file()).toBe('Phone A calibration.txt'))
    act(() => engine.setSetup({ phoneId: 'b' }))
    await waitFor(() => expect(file()).toBe('Phone B calibration.txt'))
    expect(screen.queryByTestId('replacement-mic-file')).toBeNull()
  })

  it('is asked for when the phone that takes over has none', async () => {
    savePhoneFile('a', 'Phone A')
    const engine = surveyWith({ micSource: 'phone', phoneId: 'a' })
    render(<Notices engine={engine} />)
    act(() => engine.setSetup({ phoneId: 'b' }))
    await waitFor(() =>
      expect(screen.getByTestId('replacement-mic-file')).toHaveTextContent(
        'Phone B needs its own calibration file. Measuring is paused until you choose.',
      ),
    )
    expect(screen.queryByRole('button', { name: /^Use / })).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Continue uncalibrated' }))
    expect(screen.queryByTestId('replacement-mic-file')).toBeNull()
    expect(engine.getState().draft.setup.flatMicFor).toBe('phone:b')
    expect(loadMicByDevice()).toEqual({})
  })

  it('is used in Setup, for the only paired phone', async () => {
    mockState.remoteDevices = [pairedPhone('a', 'Phone A')]
    savePhoneFile('a', 'Phone A')
    const engine = surveyWith({ micSource: 'phone' }, { step: 'setup' })
    render(<Notices engine={engine} />)
    await waitFor(() => expect(engine.getState().draft.micId).toBe('imported'))
    // Another phone that joins now is not the one with this file.
    act(() => engine.setSetup({ phoneId: 'b' }))
    expect(engine.getState().draft.micId).toBe('native')
  })

  it('never goes unasked to another phone with the same name', async () => {
    mockState.remoteDevices = [pairedPhone('a', 'iPhone'), pairedPhone('b', 'iPhone')]
    savePhoneFile('a', 'iPhone')
    const engine = surveyWith({ micSource: 'phone', phoneId: 'a' })
    render(<Notices engine={engine} />)
    const micId = () => engine.getState().draft.micId
    await waitFor(() => expect(micId()).toBe('imported'))
    act(() => engine.setSetup({ phoneId: 'b' }))
    await settle()
    expect(micId()).toBe('native')
    expect(screen.getByTestId('replacement-mic-file')).toHaveTextContent(
      'iPhone needs its own calibration file.',
    )
    // It may be the same phone, paired twice.
    fireEvent.click(screen.getByRole('button', { name: 'Use iPhone calibration.txt' }))
    await waitFor(() => expect(micId()).toBe('imported'))
  })

  it('is used after the phone was paired again', async () => {
    mockState.remoteDevices = [pairedPhone('new', 'iPhone')]
    savePhoneFile('a', 'iPhone')
    const engine = surveyWith({ micSource: 'phone', phoneId: 'new' })
    render(<Notices engine={engine} />)
    await waitFor(() => expect(engine.getState().draft.micId).toBe('imported'))
  })

  it('is left out by choice, and for spots measured without it', async () => {
    savePhoneFile('a', 'Phone A')
    const phone = { micSource: 'phone' as const, phoneId: 'a' }
    const chosen = surveyWith({ ...phone, flatMicFor: 'phone:a' })
    const { points } = createDraft()
    const measured = surveyWith(phone, {
      points: points.map((point, index) => ({ ...point, captured: index === 0 })),
    })
    render(<Notices engine={chosen} />)
    render(<Notices engine={measured} />)
    await settle()
    expect(chosen.getState().draft.micId).toBe('native')
    expect(measured.getState().draft.micId).toBe('native')
  })
})
