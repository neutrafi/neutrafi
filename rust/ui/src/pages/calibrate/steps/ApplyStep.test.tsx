import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ApplyStep } from './ApplyStep'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import * as api from '@/lib/api'
import { newSound } from '@/lib/outputView'
import { playOnMeasuredChannels } from '@/lib/measuredChannels'
import { getOutputsState } from '@/lib/outputsApi'
import { loadReminderMonths } from '@/lib/reminder'
import { outputSounds } from '@/lib/soundsApi'
import {
  resetMockBackend,
  resetOutputsMock,
  buildVerification,
  createMockSurveyEngine,
} from '@/lib/mock'
import {
  createDraft,
  saveRefineRecord,
  STEP_INDEX,
  type SavedRoomProfile,
  type SurveyState,
} from '@/lib/survey'
import { CorrectionProvider } from '@/hooks/useCorrection'
import type { RemoteViewSpec } from '@/lib/remoteView'
import type { RemoteActionNotice } from '@/lib/remoteViewApi'

vi.mock('@/lib/soundsApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/soundsApi')>()),
  outputSounds: vi.fn(),
}))

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  profileActivate: vi.fn(),
  restoreProfileVersion: vi.fn(),
  startAudio: vi.fn(),
}))

let phoneSends: (action: RemoteActionNotice['action']) => void = () => {}
const phoneShows = vi.fn<(view: RemoteViewSpec | null) => void>()
vi.mock('@/hooks/useRemoteView', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/hooks/useRemoteView')>()),
  usePublishRemoteView: (view: RemoteViewSpec | null) => phoneShows(view),
  useRemoteActions: (handler: (notice: RemoteActionNotice) => void) => {
    phoneSends = (action) => handler({ surveyId: 'srv_1', action })
  },
}))

const savedProfile: SavedRoomProfile = {
  version: 1,
  name: 'Studio room',
  points: 5,
  activePoints: 5,
  verifiedAt: 0,
  rmsDb: 1.4,
  rt60S: 0.31,
  safetyGainDb: -4.5,
  stale: false,
  profileId: 'room-new',
}

function renderStep(patch: Partial<SurveyState> = {}, onRefine?: () => void) {
  const engine = createMockSurveyEngine({ persist: false })
  const state: SurveyState = {
    ...engine.getState(),
    stepIndex: STEP_INDEX.apply,
    ...patch,
  }
  render(
    <AppearanceProvider>
      <CorrectionProvider enabled onEnabledChange={() => {}}>
        <ApplyStep state={state} engine={engine} onRefine={onRefine} />
      </CorrectionProvider>
    </AppearanceProvider>,
  )
  return engine
}

/** What the output that plays, `out-main`, used before the survey saved. */
function correctionBefore(correction: string | null, output = 'out-main') {
  vi.mocked(outputSounds).mockResolvedValue({
    playing: 'out-main',
    sounds: { [output]: { ...newSound(), correction } },
  })
}

/** A seat check whose RMS is higher than with the filter before it. */
const worseVerification = {
  ...buildVerification('fail'),
  comparedWith: 'previous' as const,
  rmsBeforeDb: 2.8,
  rmsAfterDb: 3.4,
}

describe('ApplyStep', () => {
  it('can finish without the check when the check failed', async () => {
    const user = userEvent.setup()
    const engine = renderStep({ savedProfile, error: 'The sweep was too quiet to trust.' })
    const accept = vi.spyOn(engine, 'acceptVerification')
    await user.click(screen.getByRole('button', { name: 'Finish without the check' }))
    expect(accept).toHaveBeenCalledOnce()
    expect(engine.getState()).toMatchObject({ accepted: true, error: null })
  })

  it('lets the phone repeat a check that failed, or finish without it', () => {
    const error = 'The sweep was too quiet to trust.'
    const engine = renderStep({ savedProfile, error })
    const verify = vi.spyOn(engine, 'verify').mockResolvedValue()
    const accept = vi.spyOn(engine, 'acceptVerification')
    expect(phoneShows).toHaveBeenLastCalledWith(
      expect.objectContaining({
        actions: ['retry', 'skip'],
        data: expect.objectContaining({
          body: `${error} The filter is saved and on. The check is still missing.`,
        }) as unknown,
      }),
    )
    phoneSends('retry')
    expect(verify).toHaveBeenCalledOnce()
    expect(accept).not.toHaveBeenCalled()
    phoneSends('skip')
    expect(accept).toHaveBeenCalledOnce()
  })

  it('lets the phone continue from a result, and not while the check runs', () => {
    const running = renderStep({ savedProfile, busy: 'verify' })
    const early = vi.spyOn(running, 'acceptVerification')
    phoneSends('continue')
    phoneSends('skip')
    expect(early).not.toHaveBeenCalled()

    const engine = renderStep({ savedProfile, verification: buildVerification('pass') })
    const accept = vi.spyOn(engine, 'acceptVerification')
    phoneSends('continue')
    expect(accept).toHaveBeenCalledOnce()
  })

  it('does not offer to skip a check that runs', () => {
    renderStep({ savedProfile, busy: 'verify' })
    expect(screen.queryByRole('button', { name: 'Finish without the check' })).toBeNull()
  })

  beforeEach(() => {
    window.localStorage.clear()
    resetMockBackend()
    resetOutputsMock()
    correctionBefore(null)
    vi.mocked(api.profileActivate)
      .mockReset()
      .mockResolvedValue({} as never)
    vi.mocked(api.restoreProfileVersion)
      .mockReset()
      .mockResolvedValue({} as never)
    vi.mocked(api.startAudio)
      .mockReset()
      .mockResolvedValue({ running: true, sampleRate: 48_000, bufferFrames: 512, message: '' })
  })

  it('shows the apply stages and the profile without any toggles', () => {
    renderStep()
    expect(screen.queryAllByRole('checkbox')).toHaveLength(0)
    expect(screen.getByRole('heading', { name: 'Applying' })).toBeInTheDocument()
    const stages = screen.getByRole('list', { name: 'Apply progress' })
    expect(stages).toHaveTextContent('Saving')
    expect(stages).toHaveTextContent('Activating')
    expect(stages).toHaveTextContent('Verifying at the seat')
    expect(stages).toHaveTextContent('Measuring the filter in use')
    expect(
      screen.getByText(/A sweep plays through the filter in use, then one through the new filter/),
    ).toBeInTheDocument()
  })

  it('saves and checks on arrival once a design exists', () => {
    const engine = createMockSurveyEngine({ persist: false })
    const saveAndVerify = vi.spyOn(engine, 'saveAndVerify').mockResolvedValue()
    const state: SurveyState = {
      ...engine.getState(),
      stepIndex: STEP_INDEX.apply,
      design: {} as SurveyState['design'],
    }
    const { rerender } = render(<ApplyStep state={state} engine={engine} />, {
      wrapper: ({ children }) => (
        <CorrectionProvider enabled onEnabledChange={() => {}}>
          {children}
        </CorrectionProvider>
      ),
    })
    rerender(<ApplyStep state={{ ...state }} engine={engine} />)
    expect(saveAndVerify).toHaveBeenCalledTimes(1)
  })

  it('starts live audio with the main switch, and shows why when it cannot', async () => {
    vi.mocked(api.startAudio).mockRejectedValue(
      new api.ApiError({ code: 'audio', message: 'The speakers are in use.' }),
    )
    const onEnabledChange = vi.fn()
    const engine = createMockSurveyEngine({ persist: false })
    vi.spyOn(engine, 'saveAndVerify').mockImplementation(async (startAudio) => startAudio?.())
    const state = { ...engine.getState(), design: {} as SurveyState['design'] }
    render(
      <CorrectionProvider enabled onEnabledChange={onEnabledChange}>
        <ApplyStep state={state} engine={engine} />
      </CorrectionProvider>,
    )
    await waitFor(() => expect(api.startAudio).toHaveBeenCalledTimes(1))
    expect(onEnabledChange).toHaveBeenCalledWith(true)
    const notice = await screen.findByTestId('not-heard-notice')
    await waitFor(() => expect(notice).toHaveTextContent('System audio did not start'))
    expect(notice).toHaveTextContent('The speakers are in use.')
    expect(screen.getByRole('button', { name: 'Retry' })).toBeEnabled()
  })

  it('shows no progress after a check that was refused', () => {
    renderStep({ savedProfile, verification: null })
    expect(screen.getByText('Verifying at the seat')).toBeInTheDocument()
    expect(document.querySelector('.animate-spin')).toBeNull()
  })

  it('keeps the previous filter by default when the new one measured worse', async () => {
    correctionBefore('room-previous')
    renderStep({ savedProfile, verification: worseVerification })

    expect(screen.getByText('The new filter measured worse')).toBeInTheDocument()
    expect(
      screen.getByText(
        'At your seat it is 0.6 dB further from the target than with your previous filter.',
      ),
    ).toBeInTheDocument()
    expect(screen.getByTestId('verification-measured')).toHaveTextContent(
      'Before is your previous filter. Both were measured at the seat just now.',
    )
    await waitFor(() => expect(api.profileActivate).toHaveBeenCalledWith('room-previous', null))
    expect(screen.getByRole('radio', { name: /Keep previous filter/ })).toHaveAttribute(
      'aria-checked',
      'true',
    )
  })

  it('gives the previous filter back to the output that was measured', async () => {
    correctionBefore('room-headphones', 'out-hdmi')
    const draft = createDraft({ id: 'measured-on-hdmi' })
    draft.setup.outputUid = 'out-hdmi'
    renderStep({ draft, savedProfile, verification: worseVerification })
    await waitFor(() =>
      expect(api.profileActivate).toHaveBeenCalledWith('room-headphones', 'out-hdmi'),
    )
  })

  it('restores the previous document when a refine measures worse', async () => {
    correctionBefore('room-new')
    renderStep({
      savedProfile,
      verification: worseVerification,
      refine: { profileId: 'room-new', kept: 5 },
    })
    await waitFor(() =>
      expect(api.restoreProfileVersion).toHaveBeenCalledWith('room-new', 'previous'),
    )
    expect(api.profileActivate).not.toHaveBeenCalled()
  })

  it('switches a refine back to the refined filter when Use new filter is chosen', async () => {
    const user = userEvent.setup()
    correctionBefore('room-new')
    renderStep({
      savedProfile,
      verification: worseVerification,
      refine: { profileId: 'room-new', kept: 5 },
    })
    await waitFor(() =>
      expect(api.restoreProfileVersion).toHaveBeenCalledWith('room-new', 'previous'),
    )

    await user.click(screen.getByRole('radio', { name: 'Use new filter' }))

    await waitFor(() =>
      expect(api.restoreProfileVersion).toHaveBeenCalledWith('room-new', 'refined'),
    )
  })

  it('moves the sound with the filter that is on, and says where it plays', async () => {
    const user = userEvent.setup()
    correctionBefore('room-previous')
    const route = async () => (await getOutputsState()).activeRouteId
    const draft = createDraft()
    draft.setup = {
      ...draft.setup,
      output: 'Main Output',
      outputUid: 'out-main',
      outputPair: 4,
    }
    // Apply moved it from Main Monitors before it checked both filters.
    const soundMove = await playOnMeasuredChannels(draft)
    expect(await route()).toBe('route-cue')
    renderStep({ draft, savedProfile, soundMove, verification: worseVerification })

    await waitFor(() =>
      expect(screen.getByTestId('sound-moved')).toHaveTextContent(
        /^Sound is back on Main Monitors\.$/,
      ),
    )
    expect(api.profileActivate).toHaveBeenLastCalledWith('room-previous', 'out-main')
    expect(await route()).toBe('route-main')

    await user.click(screen.getByRole('radio', { name: 'Use new filter' }))
    await waitFor(() =>
      expect(screen.getByTestId('sound-moved')).toHaveTextContent(
        'Sound moved to channels 5 and 6 of Main Output, where this room was measured.',
      ),
    )
    expect(api.profileActivate).toHaveBeenLastCalledWith('room-new', 'out-main')
    expect(await route()).toBe('route-cue')
  })

  it('leaves the sound on the measured channels while the new filter is still on', async () => {
    vi.mocked(api.profileActivate).mockRejectedValue(
      new api.ApiError({ code: 'io', message: 'disk error' }),
    )
    const draft = createDraft()
    draft.setup = { ...draft.setup, output: 'Main Output', outputUid: 'out-main', outputPair: 4 }
    const soundMove = await playOnMeasuredChannels(draft)
    renderStep({ draft, savedProfile, soundMove, verification: worseVerification })
    expect(await screen.findByRole('alert')).toHaveTextContent('The new filter is still on')
    expect(screen.getByTestId('sound-moved')).toHaveTextContent('Sound moved to channels 5 and 6')
    expect((await getOutputsState()).activeRouteId).toBe('route-cue')
  })

  it('says so when the previous filter could not be brought back', async () => {
    const user = userEvent.setup()
    vi.mocked(api.restoreProfileVersion).mockRejectedValue(
      new api.ApiError({ code: 'io', message: 'read profile backup: disk error' }),
    )
    renderStep({
      savedProfile,
      verification: worseVerification,
      refine: { profileId: 'room-new', kept: 5 },
    })
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'The new filter is still on: read profile backup: disk error',
    )

    // The new filter never left, so choosing it needs no restore.
    await user.click(screen.getByRole('radio', { name: 'Use new filter' }))
    await waitFor(() => expect(api.profileActivate).toHaveBeenCalledWith('room-new', null))
    expect(api.restoreProfileVersion).toHaveBeenCalledTimes(1)
    await waitFor(() => expect(screen.queryByRole('alert')).toBeNull())
  })

  it('switches filters in the order they were chosen', async () => {
    const user = userEvent.setup()
    let finishRestore = () => {}
    vi.mocked(api.restoreProfileVersion).mockImplementationOnce(
      () => new Promise((resolve) => (finishRestore = () => resolve({} as never))),
    )
    renderStep({
      savedProfile,
      verification: worseVerification,
      refine: { profileId: 'room-new', kept: 5 },
    })
    await waitFor(() => expect(api.restoreProfileVersion).toHaveBeenCalledTimes(1))
    await user.click(screen.getByRole('radio', { name: 'Use new filter' }))
    expect(api.restoreProfileVersion).toHaveBeenCalledTimes(1)
    finishRestore()
    await waitFor(() =>
      expect(api.restoreProfileVersion).toHaveBeenLastCalledWith('room-new', 'refined'),
    )
  })

  it('goes back to the profile without a filter when none came before', async () => {
    renderStep({ savedProfile, verification: worseVerification })
    await waitFor(() => expect(api.profileActivate).toHaveBeenCalledWith('flat', null))
  })

  it('activates the new filter when it is chosen anyway', async () => {
    const user = userEvent.setup()
    renderStep({ savedProfile, verification: worseVerification })

    await user.click(screen.getByRole('radio', { name: 'Use new filter' }))

    await waitFor(() => expect(api.profileActivate).toHaveBeenCalledWith('room-new', null))
    expect(screen.getByRole('radio', { name: 'Use new filter' })).toHaveAttribute(
      'aria-checked',
      'true',
    )
  })

  it('reports a verified seat with before and after', () => {
    const verification = { ...buildVerification('pass'), rmsBeforeDb: 4.6, rmsAfterDb: 1.8 }
    renderStep({ savedProfile, verification })
    expect(screen.getByTestId('verification-outcome')).toHaveTextContent('Verified')
    expect(screen.getByText('from target at your seat')).toBeInTheDocument()
    expect(screen.getByText('4.6 dB')).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'At your seat' })).toBeInTheDocument()
  })

  it('says the demo room skips verification on All set', () => {
    const draft = { ...createDraft(), name: 'Demo room (simulated)' }
    renderStep({ draft, savedProfile, accepted: true, demo: true })
    expect(screen.getByTestId('demo-verification-skipped')).toHaveTextContent(
      'Verification is skipped because the demo room has no seat.',
    )
  })

  it('shows All set with the profile age and persists a reminder choice', async () => {
    const user = userEvent.setup()
    renderStep({ savedProfile, verification: buildVerification('pass'), accepted: true })

    expect(screen.getByText('Measured today')).toBeInTheDocument()
    expect(screen.getByText('Room correction on · Living-room warm · Normal')).toBeInTheDocument()
    expect(
      screen.getByText('A reminder only. Neutrafi never listens in the background.'),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: '6 months' }))

    await waitFor(() =>
      expect(screen.getByRole('button', { name: '6 months' })).toHaveAttribute(
        'aria-pressed',
        'true',
      ),
    )
    await waitFor(async () => expect(await loadReminderMonths()).toBe(6))
  })

  it('offers Refine on All set while the profile keeps its survey', async () => {
    const user = userEvent.setup()
    const onRefine = vi.fn()
    saveRefineRecord('room-new', { draft: createDraft() })
    renderStep({ savedProfile, verification: buildVerification('pass'), accepted: true }, onRefine)

    await user.click(screen.getByTestId('all-set-refine'))
    expect(onRefine).toHaveBeenCalledTimes(1)
    expect(screen.getByText('You can also refine it later from Calibrate.')).toBeInTheDocument()
  })

  it('hides the Refine button when nothing was kept to refine', () => {
    renderStep({ savedProfile, verification: buildVerification('pass'), accepted: true }, vi.fn())
    expect(screen.queryByTestId('all-set-refine')).toBeNull()
  })
})
