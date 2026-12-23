import { LEVEL_READINGS, MOCK_INPUT_DEVICES } from '@/lib/mock'
import { act, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useSyncExternalStore } from 'react'
import { createSurveyEngine } from '@/lib/roomApi'
import { LiveTrackingProvider, type LiveTracking } from '@/hooks/useLiveTracking'
import { LevelStep } from './LevelStep'
import { MIC_LIBRARY_KEY, type MicLibrary } from '@/lib/micLibrary'
import type { RemoteActionNotice } from '@/lib/remoteViewApi'

import {
  createDraft,
  createInitialState,
  type LevelReading,
  type LevelState,
  type SurveyDraft,
  type SurveyEngine,
  type SurveyState,
} from '@/lib/survey'

const phone = vi.hoisted((): { send: (notice: RemoteActionNotice) => void } => ({
  send: () => {},
}))
// These tests play the desktop app; the browser preview has no phone to follow.
vi.mock('@/lib/remoteView', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/remoteView')>()),
  remoteFollows: () => true,
}))
vi.mock('@/hooks/useRemoteView', () => ({
  useRemoteActions: (handler: (notice: RemoteActionNotice) => void) => {
    phone.send = handler
  },
}))

function reading(patch: Partial<LevelReading> & { state: LevelState }): LevelReading {
  return {
    levelDb: -18.2,
    noiseFloorDb: -64,
    snrDb: 46,
    clipping: 'none',
    driftMs: 0,
    title: 'Room is quiet enough.',
    fix: 'Keep the mic where the seat is.',
    ...patch,
  }
}

/** A mic file saved to the library and active on the draft. */
function calibratedMic(sensitivityDb: number | null) {
  const library: MicLibrary = {
    mics: [
      {
        id: 'mic-1',
        model: 'UMIK-1',
        serial: null,
        orientation: 90,
        sensitivityDb,
        range: '20–20000 Hz',
        points: 3,
        fileName: 'umik.txt',
        calibrationText: '# Sensitivity: -38.0 dB\n20 0\n1000 0\n20000 0\n',
        addedAt: '2026-01-01',
      },
    ],
    defaultId: 'mic-1',
  }
  window.localStorage.setItem(MIC_LIBRARY_KEY, JSON.stringify(library))
  return {
    fileName: 'umik.txt',
    model: 'UMIK-1',
    serial: null,
    orientation: 90 as const,
    pointCount: 3,
    minHz: 20,
    maxHz: 20_000,
  }
}

function harness({
  uid = 'mock-umik-1',
  micSource,
  importedMic = null,
  result = reading({ state: 'good' }),
  lowered = false,
}: {
  uid?: string
  micSource?: 'device' | 'phone'
  importedMic?: SurveyDraft['importedMic']
  result?: LevelReading
  /** The engine lowered the test level after this check. */
  lowered?: boolean
} = {}) {
  const base = createDraft()
  const draft: SurveyDraft = {
    ...base,
    setup: {
      ...base.setup,
      input: uid === 'mock-volt-2' ? 'Volt 2' : 'UMIK-1',
      inputUid: uid,
      micSource,
    },
    micId: importedMic ? 'imported' : 'native',
    importedMic,
  }
  const props: SurveyState = {
    ...createInitialState(draft),
    inputs: [...MOCK_INPUT_DEVICES],
    permission: 'authorized',
  }
  const live: SurveyState = { ...props }
  // The check stays pending until the test lets it finish, so the tests can
  // see the test-sound prompt while the burst is "playing".
  let finish!: () => void
  const gate = new Promise<void>((resolve) => {
    finish = resolve
  })
  const engine = {
    getState: () => live,
    subscribe: () => () => {},
    checkLevel: vi.fn(async () => {
      await gate
      live.level = result
      live.levelLowered = lowered
    }),
    setLevelState: vi.fn((level: LevelState) => {
      live.level = LEVEL_READINGS[level]
    }),
    next: vi.fn(),
  } as unknown as SurveyEngine
  render(<LevelStep state={props} engine={engine} />)
  return { engine, finishCheck: finish }
}

/** Advance past the prompts and land on the after-test card. */
async function walkToResult(
  user: ReturnType<typeof userEvent.setup>,
  finishCheck: () => void,
  { interfaceMic = false } = {},
) {
  await user.click(screen.getByTestId('level-next'))
  if (interfaceMic) {
    expect(screen.getByTestId('level-prompt')).toHaveAttribute('data-prompt', 'gain')
    await user.click(screen.getByTestId('level-next'))
  }
  expect(screen.getByTestId('level-prompt')).toHaveAttribute('data-prompt', 'test')
  expect(screen.getByText('Playing a test sound…')).toBeInTheDocument()
  finishCheck()
  await screen.findByTestId('level-result')
}

beforeEach(() => {
  window.localStorage.clear()
})

describe('LevelStep prompts', () => {
  it('skips the gain prompt for a fixed-gain mic and runs the test', async () => {
    const user = userEvent.setup()
    const { engine, finishCheck } = harness()
    const card = screen.getByTestId('level-prompt')
    expect(card).toHaveAttribute('data-prompt', 'volume')
    expect(
      within(card).getByText('Set your speakers to the volume you usually listen at.'),
    ).toBeInTheDocument()
    expect(screen.getByText('Skipped: this mic has fixed gain')).toBeInTheDocument()

    await walkToResult(user, finishCheck)
    expect(engine.checkLevel).toHaveBeenCalledTimes(1)
    expect(
      screen.queryByText(
        'Set the mic gain on your interface so the meter stays green while the test plays.',
      ),
    ).not.toBeInTheDocument()
  })

  it('shows no reading before a level check has run', async () => {
    const user = userEvent.setup()
    harness({ uid: 'mock-volt-2' })
    await user.click(screen.getByTestId('level-next'))
    expect(screen.getByTestId('level-state')).toHaveTextContent('Not checked yet')
    expect(screen.getByRole('meter', { name: 'Measurement input level' })).toHaveAttribute(
      'aria-valuetext',
      'Not checked yet',
    )
    expect(screen.queryByText(/-18\.2/)).toBeNull()
  })

  it('shows the gain prompt for an interface mic before the test', async () => {
    const user = userEvent.setup()
    const { engine, finishCheck } = harness({ uid: 'mock-volt-2' })
    await user.click(screen.getByTestId('level-next'))
    const card = screen.getByTestId('level-prompt')
    expect(card).toHaveAttribute('data-prompt', 'gain')
    expect(
      within(card).getByText(
        'Set the mic gain on your interface so the meter stays green while the test plays.',
      ),
    ).toBeInTheDocument()
    expect(screen.getAllByText('Interface mics only').length).toBeGreaterThan(0)
    expect(screen.queryByText('Skipped: this mic has fixed gain')).not.toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Play test sound' }))
    expect(engine.checkLevel).toHaveBeenCalledTimes(1)
    expect(screen.getByTestId('level-prompt')).toHaveAttribute('data-prompt', 'gain')

    await user.click(screen.getByTestId('level-next'))
    expect(screen.getByTestId('level-prompt')).toHaveAttribute('data-prompt', 'test')
    finishCheck()
    await screen.findByTestId('level-result')
    expect(engine.checkLevel).toHaveBeenCalledTimes(2)
  })

  it('treats the paired phone as fixed gain', async () => {
    const user = userEvent.setup()
    const { finishCheck } = harness({ micSource: 'phone', uid: 'mock-volt-2' })
    await user.click(screen.getByTestId('level-next'))
    expect(screen.getByTestId('level-prompt')).toHaveAttribute('data-prompt', 'test')
    expect(screen.getByText('Skipped: this mic has fixed gain')).toBeInTheDocument()
    finishCheck()
    await screen.findByTestId('level-result')
    expect(
      screen.queryByText(
        'Set the mic gain on your interface so the meter stays green while the test plays.',
      ),
    ).not.toBeInTheDocument()
  })

  it('shows the test and its result when the phone starts it', async () => {
    const { engine, finishCheck } = harness({ micSource: 'phone' })
    expect(screen.getByTestId('level-steps')).toHaveTextContent('Your phone · fixed gain')
    act(() => phone.send({ surveyId: 's', action: 'retry' }))
    expect(screen.getByTestId('level-prompt')).toHaveAttribute('data-prompt', 'test')
    finishCheck()
    await screen.findByTestId('level-result')
    expect(engine.checkLevel).toHaveBeenCalledTimes(1)
  })

  it('starts the phone microphone again before the test when it had stopped', async () => {
    const user = userEvent.setup()
    let answer: (running: boolean) => void = () => {}
    const restart = vi.fn(() => new Promise<boolean>((resolve) => (answer = resolve)))
    const tracking = { running: false, restart } as unknown as LiveTracking
    const base = createDraft()
    const draft = { ...base, setup: { ...base.setup, micSource: 'phone' as const } }
    const state = createInitialState(draft)
    let level: LevelReading | null = null
    const engine = {
      getState: () => ({ ...state, level }),
      checkLevel: vi.fn(async () => {
        level = LEVEL_READINGS.good
      }),
    } as unknown as SurveyEngine
    render(
      <LiveTrackingProvider value={tracking}>
        <LevelStep state={state} engine={engine} />
      </LiveTrackingProvider>,
    )
    await user.click(screen.getByTestId('level-next'))
    expect(screen.getByText('Waiting for the phone…')).toBeInTheDocument()

    // The phone does not answer, then does at the second try.
    answer(false)
    expect(await screen.findByText('The test could not run')).toBeInTheDocument()
    await user.click(screen.getByTestId('level-test-again'))
    expect(engine.checkLevel).not.toHaveBeenCalled()
    answer(true)
    await screen.findByTestId('level-result')
    expect(engine.checkLevel).toHaveBeenCalledTimes(1)
  })

  it('offers to go on without a check when the phone cannot stream', async () => {
    const user = userEvent.setup()
    const base = createDraft()
    const draft: SurveyDraft = {
      ...base,
      setup: { ...base.setup, input: 'UMIK-1', inputUid: 'mock-umik-1', micSource: 'phone' },
      micId: 'native',
      importedMic: null,
    }
    const state: SurveyState = {
      ...createInitialState(draft),
      inputs: [...MOCK_INPUT_DEVICES],
      permission: 'authorized',
    }
    const engine = {
      getState: () => ({ ...state, error: 'no stream' }),
      subscribe: () => () => {},
      checkLevel: vi.fn().mockResolvedValue(undefined),
      setLevelState: vi.fn(),
      next: vi.fn(),
    } as unknown as SurveyEngine
    render(<LevelStep state={state} engine={engine} />)

    await user.click(screen.getByTestId('level-next'))
    expect(screen.getByTestId('level-prompt')).toHaveAttribute('data-prompt', 'test')
    expect(await screen.findByTestId('level-skip-phone')).toBeInTheDocument()
    expect(screen.getByText('Continue without a level check')).toBeInTheDocument()
    expect(screen.getByText('The test could not run')).toBeInTheDocument()
    expect(screen.queryByText('Playing a test sound…')).toBeNull()

    await user.click(screen.getByTestId('level-skip-phone'))
    expect(engine.setLevelState).toHaveBeenCalledWith('good')
    expect(engine.next).toHaveBeenCalled()
  })
})

describe('LevelStep Stop test', () => {
  it('stops the sound and offers the test again, without an error', async () => {
    const user = userEvent.setup()
    const engine = createSurveyEngine({ persist: false })
    engine.startSurvey()
    await engine.loadDevices()
    const Live = () => (
      <LevelStep state={useSyncExternalStore(engine.subscribe, engine.getState)} engine={engine} />
    )
    render(<Live />)

    await user.click(screen.getByTestId('level-next'))
    await user.click(await screen.findByRole('button', { name: 'Stop test' }))

    await waitFor(() => expect(engine.getState().busy).toBeNull())
    expect(engine.getState()).toMatchObject({ level: null, error: null })
    expect(screen.queryByText(/The test could not run/)).toBeNull()
    expect(await screen.findByTestId('level-next')).toBeEnabled()

    // An earlier result stays when a second test is stopped.
    await user.click(screen.getByTestId('level-next'))
    const again = await screen.findByTestId('level-test-again', undefined, { timeout: 3_000 })
    const reading = engine.getState().level
    await user.click(again)
    await user.click(await screen.findByRole('button', { name: 'Stop test' }))
    expect(await screen.findByTestId('level-result')).toBeInTheDocument()
    expect(engine.getState().level).toBe(reading)
    engine.dispose()
  })
})

describe('LevelStep result cards', () => {
  it('shows the seat level for a calibrated mic', async () => {
    const user = userEvent.setup()
    const { finishCheck } = harness({
      importedMic: calibratedMic(-38),
      result: reading({ state: 'good', levelDb: -58 }),
    })
    await walkToResult(user, finishCheck)
    expect(screen.getByTestId('level-result')).toHaveAttribute('data-case', 'good')
    expect(screen.getByText('74 dB at your seat (comfortable: 70–80 dB)')).toBeInTheDocument()
    expect(screen.getByText('Your level is good for measuring.')).toBeInTheDocument()
  })

  it('shows the plain line without a calibration file', async () => {
    const user = userEvent.setup()
    const { finishCheck } = harness()
    await walkToResult(user, finishCheck)
    expect(screen.getByTestId('level-result')).toHaveAttribute('data-case', 'good')
    expect(
      screen.getByRole('heading', { name: 'Your level is good for measuring.' }),
    ).toBeInTheDocument()
    expect(screen.queryByText(/dB at your seat/)).not.toBeInTheDocument()
  })

  it('warns when the seat is louder than 85 dB SPL', async () => {
    const user = userEvent.setup()
    const { finishCheck } = harness({
      importedMic: calibratedMic(-52),
      result: reading({ state: 'good', levelDb: -58 }),
    })
    await walkToResult(user, finishCheck)
    expect(screen.getByTestId('level-result')).toHaveAttribute('data-case', 'loud')
    expect(screen.getByText('88 dB at your seat')).toBeInTheDocument()
    expect(
      screen.getByText(
        'That is louder than 85 dB, which is not safe for long. Turn the speakers down.',
      ),
    ).toBeInTheDocument()
  })

  it('says the test plays quieter when a fixed-gain mic clipped', async () => {
    const user = userEvent.setup()
    const { finishCheck } = harness({
      result: reading({ state: 'clipping', clipping: '12 samples' }),
      lowered: true,
    })
    await walkToResult(user, finishCheck)
    expect(screen.getByTestId('level-result')).toHaveAttribute('data-case', 'clipLowered')
    expect(screen.getByText('Test level lowered')).toBeInTheDocument()
    expect(
      screen.getByText('The mic was overloaded, so the test now plays quieter.'),
    ).toBeInTheDocument()
  })

  it('names one fix when a fixed-gain mic clipped at the quietest test', async () => {
    const user = userEvent.setup()
    const { finishCheck } = harness({
      result: reading({ state: 'clipping', clipping: '12 samples' }),
    })
    await walkToResult(user, finishCheck)
    expect(screen.getByTestId('level-result')).toHaveAttribute('data-case', 'clipFixed')
    expect(screen.getByText('Move the mic back')).toBeInTheDocument()
    expect(
      screen.getByText(
        'The mic was overloaded. Move it a little further from the speaker or turn the speakers down.',
      ),
    ).toBeInTheDocument()
  })

  it('names one fix when an interface mic clipped', async () => {
    const user = userEvent.setup()
    const { finishCheck } = harness({ uid: 'mock-volt-2', result: reading({ state: 'clipping' }) })
    await walkToResult(user, finishCheck, { interfaceMic: true })
    expect(screen.getByTestId('level-result')).toHaveAttribute('data-case', 'clipInterface')
    expect(screen.getByText('Lower the mic gain')).toBeInTheDocument()
    expect(
      screen.getByText('The mic was overloaded. Turn the gain down a little.'),
    ).toBeInTheDocument()
  })

  it('tells a fixed-gain mic to turn the speakers up when the test was too quiet', async () => {
    const user = userEvent.setup()
    const { finishCheck } = harness({ result: reading({ state: 'too-quiet' }) })
    await walkToResult(user, finishCheck)
    expect(screen.getByTestId('level-result')).toHaveAttribute('data-case', 'quietFixed')
    expect(screen.getByText('Turn the speakers up a little')).toBeInTheDocument()
    expect(screen.getByText('The test was too quiet to measure the bass.')).toBeInTheDocument()
  })

  it('tells an interface mic to raise the gain when the test was too quiet', async () => {
    const user = userEvent.setup()
    const { finishCheck } = harness({ uid: 'mock-volt-2', result: reading({ state: 'too-quiet' }) })
    await walkToResult(user, finishCheck, { interfaceMic: true })
    expect(screen.getByTestId('level-result')).toHaveAttribute('data-case', 'quietInterface')
    expect(screen.getByText('Raise the mic gain')).toBeInTheDocument()
  })

  it('keeps the noisy card until the user keeps going', async () => {
    const user = userEvent.setup()
    const { engine, finishCheck } = harness({ result: reading({ state: 'noisy' }) })
    await walkToResult(user, finishCheck)
    expect(screen.getByTestId('level-result')).toHaveAttribute('data-case', 'noisy')
    expect(screen.getByText('The room is noisy')).toBeInTheDocument()
    expect(
      screen.getByText(
        'Something is noisy (fan, AC, traffic?). Quiet it, or keep going. A sweep the noise spoils is refused.',
      ),
    ).toBeInTheDocument()

    await user.click(screen.getByTestId('level-keep-going'))
    expect(engine.setLevelState).toHaveBeenCalledWith('good')
    expect(engine.next).toHaveBeenCalled()
  })

  it('offers no way past a microphone that changes the sound', async () => {
    const user = userEvent.setup()
    const { finishCheck } = harness({ result: LEVEL_READINGS.processed })
    await walkToResult(user, finishCheck)
    expect(screen.getByTestId('level-result')).toHaveAttribute('data-case', 'processed')
    expect(screen.getByText('The microphone changes the sound')).toBeInTheDocument()
    expect(screen.getByText(/Turn off noise suppression/)).toBeInTheDocument()
    expect(screen.getByTestId('level-test-again')).toBeEnabled()
    expect(screen.queryByTestId('level-keep-going')).toBeNull()
  })

  it('shows every measured raw meter value', async () => {
    const user = userEvent.setup()
    const bands = {
      full: { rmsDbfs: -22.4, peakDbfs: -17.1, noiseFloorDbfs: -64 },
      low: { rmsDbfs: -24.0, peakDbfs: -19.2, noiseFloorDbfs: -58 },
      mid: { rmsDbfs: -25.1, peakDbfs: -20.4, noiseFloorDbfs: -66 },
      high: { rmsDbfs: -27.8, peakDbfs: -22.9, noiseFloorDbfs: -70 },
    }
    const { finishCheck } = harness({
      result: reading({ state: 'good', levelDb: -22.4, noiseFloorDb: -64, bands }),
    })
    await walkToResult(user, finishCheck)
    await user.click(screen.getByText('Advanced · Raw meter'))
    const meter = screen.getByTestId('level-raw-meter')
    expect(meter).toHaveTextContent('Band')
    expect(meter).toHaveTextContent('RMS (dBFS)')
    expect(meter).toHaveTextContent('Peak (dBFS)')
    expect(meter).toHaveTextContent('Noise floor (dBFS)')
    for (const row of [
      ['Full band', '-22.4', '-17.1', '-64'],
      ['20–200 Hz', '-24.0', '-19.2', '-58'],
      ['200 Hz–2 kHz', '-25.1', '-20.4', '-66'],
      ['2–20 kHz', '-27.8', '-22.9', '-70'],
    ]) {
      const cells = within(meter).getByText(row[0]).closest('tr')?.querySelectorAll('td')
      expect(Array.from(cells ?? []).map((cell) => cell.textContent)).toEqual(row)
    }
  })

  it('keeps a dash for a raw meter value that was not measured', async () => {
    const user = userEvent.setup()
    const bands = {
      full: { rmsDbfs: -22.4, peakDbfs: -17.1, noiseFloorDbfs: null },
      low: { rmsDbfs: -24.0, peakDbfs: -19.2, noiseFloorDbfs: -58 },
      mid: { rmsDbfs: -25.1, peakDbfs: -20.4, noiseFloorDbfs: -66 },
      high: { rmsDbfs: -27.8, peakDbfs: -22.9, noiseFloorDbfs: -70 },
    }
    const { finishCheck } = harness({
      result: reading({ state: 'good', levelDb: -22.4, noiseFloorDb: -64, bands }),
    })
    await walkToResult(user, finishCheck)
    await user.click(screen.getByText('Advanced · Raw meter'))
    const cells = within(screen.getByTestId('level-raw-meter'))
      .getByText('Full band')
      .closest('tr')
      ?.querySelectorAll('td')
    expect(Array.from(cells ?? []).map((cell) => cell.textContent)).toEqual([
      'Full band',
      '-22.4',
      '-17.1',
      '—',
    ])
  })
})
