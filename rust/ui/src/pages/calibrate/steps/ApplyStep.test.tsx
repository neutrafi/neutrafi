import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ApplyStep } from './ApplyStep'
import * as api from '@/lib/api'
import { readReminderMonths } from '@/lib/reminder'
import {
  buildVerification,
  createMockSurveyEngine,
  STEP_INDEX,
  type SavedRoomProfile,
  type SurveyState,
} from '@/lib/survey'
import type { CorrectionSnapshot } from '@/types'

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  profileList: vi.fn(),
  profileActivate: vi.fn(),
  getCorrection: vi.fn(),
  setCorrection: vi.fn(),
}))

const savedProfile: SavedRoomProfile = {
  version: 1,
  name: 'Studio room',
  points: 5,
  activePoints: 5,
  verifiedAt: 0,
  rmsDb: 1.4,
  rt60S: 0.31,
  latencyMs: 2.1,
  safetyGainDb: -4.5,
  stale: false,
  profileId: 'room-new',
}

function correctionSnapshot(): CorrectionSnapshot {
  return {
    settings: { enabled: true, source: 'room', bands: [], preampDb: 0 },
    bypassed: false,
    compareOffsetDb: 0,
    headroomDb: -1.2,
    activeHeadroomDb: -1.2,
    bypassHeadroomDb: 0,
    preampDb: 0,
    peakGainDb: 0,
    peakFrequencyHz: 0,
    stageCount: 2,
    sampleRate: 48_000,
    channelDelayMs: [0, 0],
  }
}

function renderStep(patch: Partial<SurveyState> = {}) {
  const engine = createMockSurveyEngine({ persist: false })
  const state: SurveyState = {
    ...engine.getState(),
    stepIndex: STEP_INDEX.apply,
    ...patch,
  }
  render(<ApplyStep state={state} engine={engine} />)
  return engine
}

/** A seat check whose RMS is higher than before the correction. */
const worseVerification = { ...buildVerification('fail'), rmsBeforeDb: 2.8, rmsAfterDb: 3.4 }

describe('ApplyStep', () => {
  beforeEach(() => {
    window.localStorage.clear()
    vi.mocked(api.profileList).mockReset().mockResolvedValue({ profiles: [], activeId: null })
    vi.mocked(api.profileActivate)
      .mockReset()
      .mockResolvedValue({} as never)
    vi.mocked(api.getCorrection).mockReset().mockResolvedValue(correctionSnapshot())
    vi.mocked(api.setCorrection).mockReset().mockResolvedValue(correctionSnapshot())
  })

  it('offers no activate or verify toggles and explains the automatic check', () => {
    renderStep()
    expect(screen.queryByLabelText('Activate after saving')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('Verify after activating')).not.toBeInTheDocument()
    expect(screen.queryAllByRole('checkbox')).toHaveLength(0)
    expect(
      screen.getByText('Saving turns the correction on and checks it at your seat (about 40 s).'),
    ).toBeInTheDocument()
  })

  it('keeps the previous filter when the new one measured worse', async () => {
    const user = userEvent.setup()
    vi.mocked(api.profileList).mockResolvedValue({
      profiles: [],
      activeId: 'room-previous',
    })
    renderStep({ savedProfile, verification: worseVerification })
    await waitFor(() => expect(api.profileList).toHaveBeenCalled())

    expect(
      screen.getByText('The new filter measured worse than before at your seat.'),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Keep previous filter' }))

    await waitFor(() => expect(api.profileActivate).toHaveBeenCalledWith('room-previous'))
    expect(api.setCorrection).not.toHaveBeenCalled()
    expect(await screen.findByRole('heading', { name: 'Done' })).toBeInTheDocument()
  })

  it('turns Correction off when there is no previous filter to keep', async () => {
    const user = userEvent.setup()
    renderStep({ savedProfile, verification: worseVerification })
    await waitFor(() => expect(api.profileList).toHaveBeenCalled())

    await user.click(screen.getByRole('button', { name: 'Keep previous filter' }))

    await waitFor(() =>
      expect(api.setCorrection).toHaveBeenCalledWith(expect.objectContaining({ enabled: false })),
    )
    expect(api.profileActivate).not.toHaveBeenCalled()
    expect(await screen.findByRole('heading', { name: 'Done' })).toBeInTheDocument()
  })

  it('moves to the Done card when the new filter is used anyway', async () => {
    const user = userEvent.setup()
    renderStep({ savedProfile, verification: worseVerification })

    await user.click(screen.getByRole('button', { name: 'Use new filter' }))

    expect(await screen.findByRole('heading', { name: 'Done' })).toBeInTheDocument()
    expect(api.profileActivate).not.toHaveBeenCalled()
    expect(api.setCorrection).not.toHaveBeenCalled()
  })

  it('shows the Done card with the profile age and persists a reminder choice', async () => {
    const user = userEvent.setup()
    renderStep({ savedProfile, verification: buildVerification('pass') })

    expect(screen.getByText('Measured today · Studio room')).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'Done' })).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: '6 months' }))

    expect(screen.getByRole('button', { name: '6 months' })).toHaveAttribute('aria-pressed', 'true')
    expect(readReminderMonths()).toBe(6)
  })
})
