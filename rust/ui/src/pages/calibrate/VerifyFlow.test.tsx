import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import * as api from '@/lib/api'
import { ApiError } from '@/lib/api'
import { resetMockBackend, resetOutputsMock } from '@/lib/mock'
import { getOutputsState, routeInUse, selectOutput } from '@/lib/outputsApi'
import {
  DRAFT_STORAGE_KEY,
  createDraft,
  loadRefineRecord,
  loadRoomProfile,
  saveRefineRecord,
  saveRoomProfile,
  type SavedRoomProfile,
  type SurveyDraft,
  type VerificationResult,
} from '@/lib/survey'
import * as roomApi from '@/lib/roomApi'
import { CorrectionProvider } from '@/hooks/useCorrection'
import { RoomSurvey } from './RoomSurvey'

vi.mock('@/lib/roomApi', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/roomApi')>()
  return {
    ...actual,
    roomRedesign: vi.fn(actual.roomRedesign),
    verifyPosition: vi.fn(),
  }
})

const PROFILE_ID = 'room-test'
const initialDraft = createDraft({ id: 'survey-verify' })
const draft = {
  ...initialDraft,
  setup: { ...initialDraft.setup, output: 'Main Output', outputUid: 'out-main' },
}

function savedProfile(patch: Partial<SavedRoomProfile> = {}): SavedRoomProfile {
  return {
    version: 1,
    name: 'Den',
    points: 7,
    activePoints: 7,
    verifiedAt: 100,
    rmsDb: 2.2,
    rt60S: 0.31,
    safetyGainDb: -4.5,
    stale: false,
    profileId: PROFILE_ID,
    designId: 'design-1',
    ...patch,
  }
}

async function saveRoom(profile = savedProfile()) {
  const seed = await api.profileGet('studio-room')
  const saved = await api.profileSave({
    ...seed,
    id: PROFILE_ID,
    name: profile.name,
    correction:
      seed.correction.mode === 'room'
        ? { ...seed.correction, profileId: PROFILE_ID }
        : seed.correction,
  })
  saveRoomProfile(profile)
  saveRefineRecord(PROFILE_ID, { draft, seatAnchor: { xM: 0.1, yM: 1.2 } })
  return saved
}

function verification(
  outcome: VerificationResult['outcome'],
  patch: Partial<VerificationResult> = {},
) {
  return {
    outcome,
    rmsBeforeDb: 3.2,
    rmsAfterDb: outcome === 'fail' ? 3.6 : 1.4,
    spatialBeforeDb: 1.5,
    spatialAfterDb: 1.0,
    rt60S: 0.31,
    clipping: 'none',
    note: 'Measured at the seat.',
    rows: [],
    curves: {
      before: [
        { hz: 100, db: 3 },
        { hz: 1000, db: 0 },
      ],
      after: [
        { hz: 100, db: 1 },
        { hz: 1000, db: 0 },
      ],
      target: [
        { hz: 100, db: 0 },
        { hz: 1000, db: 0 },
      ],
    },
    ...patch,
  } as VerificationResult
}

function renderVerify(initialDraft: SurveyDraft = draft) {
  const onExit = vi.fn()
  const onMeasureAgain = vi.fn()
  render(
    <AppearanceProvider>
      <CorrectionProvider enabled onEnabledChange={() => {}}>
        <RoomSurvey
          mode="verify"
          initialDraft={initialDraft}
          verify={{ profileId: PROFILE_ID, profile: loadRoomProfile()! }}
          onExit={onExit}
          onComplete={vi.fn()}
          onMeasureAgain={onMeasureAgain}
        />
      </CorrectionProvider>
    </AppearanceProvider>,
  )
  return { onExit, onMeasureAgain }
}

async function goToCheck(user: ReturnType<typeof userEvent.setup>) {
  await screen.findByRole('heading', { level: 1, name: 'Confirm your setup' })
  // Continue waits for the device list; a click before that does nothing.
  await waitFor(() => expect(screen.getByTestId('survey-primary')).toBeEnabled())
  await user.click(screen.getByTestId('survey-primary'))
  await screen.findByRole('heading', { level: 1, name: 'Check at your seat' })
  await waitFor(() => expect(screen.queryByText('Checking the audio path…')).toBeNull())
}

beforeEach(async () => {
  window.localStorage.clear()
  resetMockBackend()
  resetOutputsMock()
  vi.mocked(roomApi.verifyPosition).mockReset()
  vi.mocked(roomApi.roomRedesign).mockReset()
  const actual = await vi.importActual<typeof import('@/lib/roomApi')>('@/lib/roomApi')
  vi.mocked(roomApi.roomRedesign).mockImplementation(actual.roomRedesign)
})

describe('Verify at your seat', () => {
  it('runs the real seat check, updates the saved profile itself, and has no Accept or mock choice', async () => {
    const user = userEvent.setup()
    await saveRoom()
    await api.profileActivate(PROFILE_ID)
    await api.startAudio()
    window.localStorage.setItem(DRAFT_STORAGE_KEY, 'keep-me')
    vi.mocked(roomApi.verifyPosition).mockResolvedValue({
      verification: verification('pass'),
    })

    renderVerify()
    // The set-up names the steps of the check, not those of a new measurement.
    expect(await screen.findByText('2 steps')).toBeInTheDocument()
    expect(screen.queryByText('Find your speakers')).toBeNull()
    await goToCheck(user)
    expect(screen.queryByRole('group', { name: 'Mock outcome' })).toBeNull()
    expect(screen.getByText('Nothing saved')).toBeInTheDocument()
    await user.click(screen.getByTestId('survey-primary'))

    expect(await screen.findByText('Verified')).toBeInTheDocument()
    expect(screen.queryByText('Nothing saved')).toBeNull()
    expect(screen.getByRole('heading', { name: 'At your seat' })).toBeInTheDocument()
    const verify = vi.mocked(roomApi.verifyPosition)
    expect(verify).toHaveBeenCalledTimes(1)
    expect(verify.mock.calls[0][0]).toMatchObject({
      id: draft.id,
      setup: expect.objectContaining({ outputUid: draft.setup.outputUid }),
    })
    expect(roomApi.roomRedesign).toHaveBeenCalledWith(
      PROFILE_ID,
      expect.objectContaining({ preset: expect.any(String) }),
    )
    expect(screen.queryByRole('button', { name: 'Accept' })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Keep previous filter' })).toBeNull()
    await waitFor(() => {
      const updated = loadRoomProfile()
      expect(updated?.verifiedAt).toBeGreaterThan(100)
      expect(updated?.rmsDb).toBe(1.4)
      expect(updated?.stale).toBe(false)
    })
    expect(window.localStorage.getItem(DRAFT_STORAGE_KEY)).toBe('keep-me')
    expect(loadRefineRecord(PROFILE_ID)?.draft.id).toBe(draft.id)
  })

  it('says which prerequisites are wrong and offers one button for each', async () => {
    const user = userEvent.setup()
    await saveRoom()
    await api.neutrafiSetEnabled(false)
    await api.correctionSetBypass(true)
    vi.mocked(roomApi.verifyPosition).mockResolvedValue({ verification: verification('pass') })

    renderVerify()
    await goToCheck(user)
    const blockers = await screen.findByTestId('verify-blockers')
    expect(blockers).toHaveTextContent('does not use this saved room')
    expect(blockers).toHaveTextContent('Neutrafi is off')
    expect(blockers).toHaveTextContent('bypassed')
    expect(blockers).toHaveTextContent('not processing audio')
    expect(screen.getByRole('button', { name: 'Use this room' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Turn Neutrafi on' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Clear bypass' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Start' })).toBeInTheDocument()
    expect(screen.getByTestId('survey-primary')).toBeDisabled()
    expect(roomApi.verifyPosition).not.toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: 'Use this room' }))
    await waitFor(() =>
      expect(screen.queryByText('The measured output does not use this saved room.')).toBeNull(),
    )
    await user.click(await screen.findByRole('button', { name: 'Clear bypass' }))
    await waitFor(() => expect(screen.queryByText(/Neutrafi is bypassed/)).toBeNull())
    await user.click(await screen.findByRole('button', { name: 'Turn Neutrafi on' }))
    await waitFor(() => expect(screen.queryByText(/Neutrafi is off/)).toBeNull())
    await user.click(await screen.findByRole('button', { name: 'Start' }))
    await waitFor(() => expect(screen.queryByTestId('verify-blockers')).toBeNull())
    expect(screen.getByTestId('survey-primary')).toBeEnabled()
  })

  it('offers one button to play on the measured output when another output is active', async () => {
    const user = userEvent.setup()
    await saveRoom()
    await api.profileActivate(PROFILE_ID)
    await api.startAudio()
    await selectOutput('out-hdmi')
    const outputs = await getOutputsState()
    const active = outputs.devices.find((device) => device.id === outputs.activeOutputId)!
    vi.mocked(roomApi.verifyPosition).mockResolvedValue({ verification: verification('pass') })

    renderVerify()
    await goToCheck(user)
    expect(await screen.findByTestId('verify-blockers')).toHaveTextContent(
      `Sound plays on ${active.name}, but this room was measured on Main Output.`,
    )
    // Main Output still has the room, whatever plays now.
    expect(screen.queryByText('The measured output does not use this saved room.')).toBeNull()
    expect(screen.getByTestId('survey-primary')).toBeDisabled()
    await user.click(screen.getByRole('button', { name: 'Use Main Output' }))
    await waitFor(() => expect(screen.queryByTestId('verify-blockers')).toBeNull())
    expect((await getOutputsState()).activeOutputId).toBe('out-main')
    expect(screen.getByTestId('survey-primary')).toBeEnabled()
  })

  it('offers the measured channels when the sound plays on others', async () => {
    const user = userEvent.setup()
    await saveRoom()
    await api.profileActivate(PROFILE_ID)
    await api.startAudio()
    vi.mocked(roomApi.verifyPosition).mockResolvedValue({ verification: verification('pass') })

    renderVerify({ ...draft, setup: { ...draft.setup, outputChannels: 4, outputPair: 2 } })
    await goToCheck(user)
    expect(await screen.findByTestId('verify-blockers')).toHaveTextContent(
      'Sound plays on channels 1 and 2, but this room was measured on channels 3 and 4.',
    )
    expect(screen.getByTestId('survey-primary')).toBeDisabled()
    await user.click(screen.getByRole('button', { name: 'Use channels 3 and 4' }))
    await waitFor(() => expect(screen.queryByTestId('verify-blockers')).toBeNull())
    expect(routeInUse(await getOutputsState())).toMatchObject({
      deviceId: 'out-main',
      leftChannel: 3,
      rightChannel: 4,
      mode: 'stereo',
    })
  })

  it('says when the measured output is not connected, with no fix button', async () => {
    const user = userEvent.setup()
    await saveRoom()
    await api.profileActivate(PROFILE_ID)
    await api.startAudio()
    resetOutputsMock('mac', 'missing')

    renderVerify()
    await goToCheck(user)
    expect(await screen.findByTestId('verify-blockers')).toHaveTextContent(
      'Main Output is not connected. Connect it to check this room.',
    )
    expect(screen.queryByRole('button', { name: /^Use Main Output$/ })).toBeNull()
    expect(screen.queryByTestId('verify-fix-output')).toBeNull()
    expect(screen.getByTestId('survey-primary')).toBeDisabled()
  })

  it('offers Measure again and Check again when the check measures worse', async () => {
    const user = userEvent.setup()
    await saveRoom()
    await api.profileActivate(PROFILE_ID)
    await api.startAudio()
    vi.mocked(roomApi.verifyPosition)
      .mockResolvedValueOnce({
        verification: verification('fail', { rmsBeforeDb: 2.0, rmsAfterDb: 3.2 }),
      })
      .mockResolvedValueOnce({ verification: verification('pass') })

    const { onMeasureAgain } = renderVerify()
    await goToCheck(user)
    await user.click(screen.getByTestId('survey-primary'))

    expect(await screen.findByText('The check measured worse')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Check again' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Measure again' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Keep previous filter' })).toBeNull()
    await waitFor(() => expect(loadRoomProfile()?.stale).toBe(true))

    await user.click(screen.getByRole('button', { name: 'Check again' }))
    expect(await screen.findByText('Verified')).toBeInTheDocument()
    expect(roomApi.verifyPosition).toHaveBeenCalledTimes(2)

    // Check again replaced the result; run a worse one to use Measure again.
    vi.mocked(roomApi.verifyPosition).mockResolvedValueOnce({
      verification: verification('fail', { rmsBeforeDb: 2.0, rmsAfterDb: 3.2 }),
    })
    await user.click(screen.getByRole('button', { name: 'Check again' }))
    await user.click(await screen.findByRole('button', { name: 'Measure again' }))
    expect(onMeasureAgain).toHaveBeenCalledTimes(1)
  })

  it('cancels a running check without changing the saved profile and says why', async () => {
    const user = userEvent.setup()
    await saveRoom()
    await api.profileActivate(PROFILE_ID)
    await api.startAudio()
    let settle: (value: { verification: VerificationResult }) => void = () => undefined
    vi.mocked(roomApi.verifyPosition).mockImplementation(
      () =>
        new Promise((resolve) => {
          settle = resolve
        }),
    )

    renderVerify()
    await goToCheck(user)
    await user.click(screen.getByTestId('survey-primary'))
    await screen.findByRole('button', { name: 'Cancel check' })
    await user.click(screen.getByRole('button', { name: 'Cancel check' }))

    expect(await screen.findByTestId('verify-error')).toHaveTextContent(
      'Check cancelled. Nothing was saved or changed.',
    )
    expect(loadRoomProfile()?.verifiedAt).toBe(100)
    expect(loadRoomProfile()?.rmsDb).toBe(2.2)
    settle({ verification: verification('pass') })
    await new Promise((resolve) => setTimeout(resolve, 20))
    expect(screen.queryByText('Verified')).toBeNull()
    expect(loadRoomProfile()?.verifiedAt).toBe(100)
  })

  it('shows why a failed check changed nothing and points to a new measurement', async () => {
    const user = userEvent.setup()
    await saveRoom()
    await api.profileActivate(PROFILE_ID)
    await api.startAudio()
    vi.mocked(roomApi.roomRedesign).mockRejectedValue(
      new ApiError({
        code: 'room.redesign.no_input',
        message: 'this room was saved before target switching; measure it again',
      }),
    )

    renderVerify()
    await goToCheck(user)
    await user.click(screen.getByTestId('survey-primary'))

    expect(await screen.findByTestId('verify-error')).toHaveTextContent(
      'This saved room has no stored design input to check. Measure the room again.',
    )
    expect(screen.getByRole('button', { name: 'Measure again' })).toBeInTheDocument()
    expect(loadRoomProfile()?.verifiedAt).toBe(100)
    expect(loadRoomProfile()?.rmsDb).toBe(2.2)
  })
})
