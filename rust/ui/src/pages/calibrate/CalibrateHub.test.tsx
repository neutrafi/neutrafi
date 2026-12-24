import { render, renderHook, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { clearStorage } from '@/lib/capturePersistence'
import { resetMockBackend, saveMockCapture } from '@/lib/mock'
import { saveMicLibrary } from '@/lib/micLibrary'
import { MIC_BY_DEVICE_KEY } from '@/lib/deviceHints'
import { CalibrateHub } from './CalibrateHub'
import * as api from '@/lib/api'
import * as hostApi from '@/lib/hostApi'
import { OutputViewProvider, useOutputView } from '@/hooks/useOutputView'
import { newSound, type OutputEntry } from '@/lib/outputView'
import {
  createDraft,
  saveRefineRecord,
  saveRoomProfile,
  type SavedRoomProfile,
  type SurveyCapture,
} from '@/lib/survey'
import { ROOM_MEASUREMENT_UNAVAILABLE } from '@/lib/measureApi'

function renderHub() {
  const onNavigate = vi.fn()
  const onDiscardDraft = vi.fn()
  render(<CalibrateHub onNavigate={onNavigate} onDiscardDraft={onDiscardDraft} />)
  return { onNavigate, onDiscardDraft }
}

beforeEach(() => {
  resetMockBackend()
  saveMicLibrary({ mics: [], defaultId: null })
  window.localStorage.removeItem(MIC_BY_DEVICE_KEY)
  window.localStorage.removeItem('neutrafi.survey.draft.v1')
})

describe('Calibrate start', () => {
  it('leads with the Calibrate speakers card and what you need', async () => {
    const user = userEvent.setup()
    const { onNavigate } = renderHub()

    expect(screen.getByRole('heading', { name: /^Calibrate$/ })).toBeInTheDocument()
    expect(
      screen.getByText(
        'Measure your speakers and room. Correction then aims for a target you choose.',
      ),
    ).toBeInTheDocument()

    const card = screen.getByTestId('hub-room')
    expect(screen.getByRole('heading', { name: 'Calibrate speakers' })).toBeInTheDocument()
    expect(card).toHaveTextContent(
      'Hold the mic at each speaker, set your level, then measure a few spots around your seat.',
    )
    expect(screen.getByText('What you need')).toBeInTheDocument()
    expect(screen.getByText('A measurement mic, or your phone')).toBeInTheDocument()
    expect(screen.getByText('Speakers at your usual volume')).toBeInTheDocument()
    expect(screen.getByText('A quiet room')).toBeInTheDocument()
    expect(
      screen.getByText('Your current Correction stays on until you apply a new one.'),
    ).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Calibrate speakers' }))
    expect(onNavigate).toHaveBeenCalledWith('survey')

    await user.click(screen.getByRole('button', { name: 'Try with a demo room' }))
    expect(onNavigate).toHaveBeenCalledWith('survey-demo')
  })

  it('on Linux offers room measurement with no unavailable reason', async () => {
    window.history.replaceState({}, '', '/?platform=linux')
    renderHub()
    expect(await screen.findByRole('button', { name: 'Calibrate speakers' })).toBeInTheDocument()
    expect(screen.queryByText(/Room measurement needs macOS/)).not.toBeInTheDocument()
    window.history.replaceState({}, '', '/')
  })

  it('says how to measure with a phone that is connected', async () => {
    const status = await api.remoteStatus()
    vi.spyOn(api, 'remoteStatus').mockResolvedValue({ ...status, connectedPhones: 1 })
    renderHub()
    const card = screen.getByTestId('hub-phone')
    await waitFor(() => expect(card).toHaveTextContent('Phone connected'))
    expect(card).toHaveTextContent('choose the phone as the microphone')
    expect(screen.getByRole('button', { name: 'Pair another phone' })).toBeInTheDocument()
    vi.mocked(api.remoteStatus).mockRestore()
  })

  it('offers phone pairing from the phone card', async () => {
    const user = userEvent.setup()
    renderHub()

    const card = screen.getByTestId('hub-phone')
    expect(screen.getByRole('heading', { name: 'Use your phone as the mic' })).toBeInTheDocument()
    expect(card).toHaveTextContent('Optional')
    expect(card).toHaveTextContent(
      'A USB or interface mic works on its own. With your phone you can also follow each step from your seat.',
    )
    expect(card).toHaveTextContent('Direct connection. Nothing is uploaded.')

    // The code shows in the card, not in a sheet, once the person asks for it.
    expect(screen.queryByTestId('phone-pairing-inline')).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Pair phone' }))
    const inline = await screen.findByTestId('phone-pairing-inline')
    expect(inline).toHaveTextContent('Scan with Neutrafi Remote')
    expect(await screen.findByText(/Expires in/)).toBeInTheDocument()
    expect(screen.queryByTestId('phone-handoff-sheet')).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Done' }))
    expect(screen.getByRole('button', { name: 'Pair phone' })).toBeInTheDocument()
  })
})

function saveProfile(patch: Partial<SavedRoomProfile> = {}) {
  saveRoomProfile({
    version: 1,
    name: 'Den',
    points: 7,
    activePoints: 7,
    verifiedAt: Date.now(),
    rmsDb: 1.4,
    rt60S: 0.31,
    safetyGainDb: -4.5,
    stale: false,
    profileId: 'room-den',
    ...patch,
  })
}

/** Keep a survey for Refine, as a finished measurement does. */
function keepSurvey(profileId: string) {
  const draft = createDraft({ id: `survey-${profileId}` })
  saveRefineRecord(profileId, { draft })
  saveMockCapture(draft.id, { handle: `${draft.id}/p0/left` } as SurveyCapture)
}

describe('CalibrateHub with two measured outputs', () => {
  beforeEach(() => window.localStorage.clear())

  it('shows, refines and verifies the room of the output on screen', async () => {
    const user = userEvent.setup()
    const onNavigate = vi.fn()
    // The TV room was saved last; the window shows the monitors.
    saveProfile({ name: 'Desk', profileId: 'room-desk', output: 'monitors' })
    saveProfile({ name: 'TV room', profileId: 'room-tv', output: 'speakers' })
    for (const id of ['room-desk', 'room-tv']) keepSurvey(id)
    const monitors: OutputEntry = {
      id: 'monitors',
      name: 'Monitors',
      kind: 'device',
      connected: true,
      playing: false,
      sound: { ...newSound(), correction: 'room-desk' },
    }
    const view = { ...renderHook(() => useOutputView()).result.current, shown: monitors }
    render(
      <OutputViewProvider value={view}>
        <CalibrateHub onNavigate={onNavigate} onDiscardDraft={async () => undefined} />
      </OutputViewProvider>,
    )

    expect(screen.getByTestId('hub-room')).toHaveTextContent('Desk')
    await user.click(screen.getByTestId('hub-refine'))
    expect(onNavigate).toHaveBeenLastCalledWith('survey-refine', 'room-desk')
    await user.click(screen.getByRole('button', { name: 'Re-verify' }))
    expect(onNavigate).toHaveBeenLastCalledWith('verify', 'room-desk')
  })
})

describe('CalibrateHub Refine', () => {
  beforeEach(() => window.localStorage.clear())

  it('shows Refine on the room profile that kept its survey', async () => {
    const user = userEvent.setup()
    const onNavigate = vi.fn()
    saveProfile()
    keepSurvey('room-den')
    render(<CalibrateHub onNavigate={onNavigate} onDiscardDraft={async () => undefined} />)

    await user.click(screen.getByTestId('hub-refine'))
    expect(onNavigate).toHaveBeenCalledWith('survey-refine', 'room-den')
  })

  it('says why a room cannot be refined once its recordings are deleted', async () => {
    saveProfile()
    keepSurvey('room-den')
    await clearStorage()
    render(<CalibrateHub onNavigate={vi.fn()} onDiscardDraft={async () => undefined} />)

    await waitFor(() => expect(screen.getByTestId('hub-refine')).toBeDisabled())
    expect(screen.getByTestId('hub-refine')).toHaveAccessibleDescription(
      'The recordings of this measurement were deleted, so it cannot be refined. Measure the room again.',
    )
  })

  it('has no Refine when the profile kept no survey', () => {
    saveProfile()
    render(<CalibrateHub onNavigate={vi.fn()} onDiscardDraft={async () => undefined} />)
    expect(screen.queryByTestId('hub-refine')).toBeNull()
  })
})

describe('CalibrateHub Re-verify', () => {
  beforeEach(() => window.localStorage.clear())

  it('disables Re-verify with the reason and New measurement without a kept survey', async () => {
    const user = userEvent.setup()
    const onNavigate = vi.fn()
    saveProfile()
    render(<CalibrateHub onNavigate={onNavigate} onDiscardDraft={async () => undefined} />)

    expect(screen.getByRole('button', { name: 'Re-verify' })).toBeDisabled()
    expect(screen.getByTestId('hub-reverify-reason')).toHaveTextContent(
      'This saved room has no measurement to check. Measure the room again.',
    )
    await user.click(screen.getByRole('button', { name: 'New measurement' }))
    expect(onNavigate).toHaveBeenCalledWith('survey')
  })

  it('disables Re-verify for the demo room, which has no seat', () => {
    saveProfile()
    saveRoomProfile({
      version: 1,
      name: 'Demo room (simulated)',
      points: 7,
      activePoints: 7,
      verifiedAt: Date.now(),
      rmsDb: 1.4,
      rt60S: 0.31,
      safetyGainDb: -4.5,
      stale: false,
      profileId: 'room-den',
    })
    saveRefineRecord('room-den', { draft: createDraft() })
    render(<CalibrateHub onNavigate={vi.fn()} onDiscardDraft={async () => undefined} />)

    expect(screen.getByRole('button', { name: 'Re-verify' })).toBeDisabled()
    expect(screen.getByTestId('hub-reverify-reason')).toHaveTextContent('demo room has no seat')
  })

  it('opens Verify when the room kept its survey', async () => {
    const user = userEvent.setup()
    const onNavigate = vi.fn()
    saveProfile()
    saveRefineRecord('room-den', { draft: createDraft() })
    render(<CalibrateHub onNavigate={onNavigate} onDiscardDraft={async () => undefined} />)

    await user.click(screen.getByRole('button', { name: 'Re-verify' }))
    expect(onNavigate).toHaveBeenCalledWith('verify', 'room-den')
  })

  it('disables Re-verify when the saved design input is gone', async () => {
    const check = vi.spyOn(api, 'roomHasDesignInput').mockResolvedValue(false)
    saveProfile()
    saveRefineRecord('room-den', { draft: createDraft() })
    render(<CalibrateHub onNavigate={vi.fn()} onDiscardDraft={async () => undefined} />)

    await waitFor(() =>
      expect(screen.getByTestId('hub-reverify-reason')).toHaveTextContent(
        'This saved room has no stored design input to check. Measure the room again.',
      ),
    )
    expect(screen.getByRole('button', { name: 'Re-verify' })).toBeDisabled()
    check.mockRestore()
  })

  it('disables Re-verify when room measurement is unavailable here', async () => {
    const host = vi.spyOn(hostApi, 'hostPermissions').mockResolvedValue({
      microphone: 'unsupported',
      systemAudio: 'unsupported',
      platform: 'windows',
      canOpenSettings: true,
      liveCorrection: false,
      roomMeasurement: false,
      bitPerfect: false,
    })
    saveProfile()
    saveRefineRecord('room-den', { draft: createDraft() })
    render(<CalibrateHub onNavigate={vi.fn()} onDiscardDraft={async () => undefined} />)

    await waitFor(() =>
      expect(screen.getByTestId('hub-reverify-reason')).toHaveTextContent(
        ROOM_MEASUREMENT_UNAVAILABLE,
      ),
    )
    expect(screen.getByRole('button', { name: 'Re-verify' })).toBeDisabled()
    host.mockRestore()
  })

  it('shows a missing measured value as missing instead of a number', () => {
    saveRoomProfile({
      version: 1,
      name: 'Den',
      points: 7,
      activePoints: 7,
      verifiedAt: Date.now(),
      rmsDb: null,
      rt60S: null,
      safetyGainDb: null,
      stale: false,
      profileId: 'room-den',
    })
    render(<CalibrateHub onNavigate={vi.fn()} onDiscardDraft={async () => undefined} />)
    const card = screen.getByTestId('hub-room')
    expect(card).toHaveTextContent('RMS error')
    expect(card).not.toHaveTextContent('1.4 dB')
    expect(screen.getAllByText('—').length).toBeGreaterThan(0)
    expect(screen.queryByText('Verified')).toBeNull()
    expect(card).toHaveTextContent('Not verified')
    expect(screen.getByText(/not checked at your seat yet/)).toBeInTheDocument()
    expect(screen.getByText(/^7 spots · /)).toBeInTheDocument()
  })
})
