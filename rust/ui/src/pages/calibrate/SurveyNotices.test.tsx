import { createMockSurveyEngine } from '@/lib/mock'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { useSyncExternalStore } from 'react'
import { beforeEach, describe, expect, it } from 'vitest'
import { loadMicByDevice, rememberMicForDevice } from '@/lib/deviceHints'
import { addMic, loadMicLibrary, saveMicLibrary } from '@/lib/micLibrary'
import { createDraft, STEP_INDEX, type SurveyEngine } from '@/lib/survey'
import { SurveyNotices } from './SurveyNotices'

const FILE = '20 0\n1000 0\n20000 1.5'

function Notices({ engine }: { engine: SurveyEngine }) {
  const state = useSyncExternalStore(engine.subscribe, engine.getState)
  return <SurveyNotices state={state} engine={engine} phoneNotice={null} />
}

/** A survey at the first spot whose UMIK-1 was just replaced by the Volt 2. */
function replaced() {
  const base = createDraft()
  const setup = { ...base.setup, input: 'UMIK-1', inputUid: 'mock-umik-1' }
  const engine = createMockSurveyEngine({
    persist: false,
    initialDraft: { ...base, setup, step: 'measure' },
    providers: {
      importMic: async (calibrationText, fileName) => ({
        ...{ fileName, calibrationText, model: 'ECM8000', serial: null, orientation: 0 as const },
        ...{ pointCount: 3, minHz: 20, maxHz: 20_000 },
      }),
    },
  })
  engine.resumeSurvey()
  engine.setInput('mock-volt-2')
  render(<Notices engine={engine} />)
  return engine
}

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
