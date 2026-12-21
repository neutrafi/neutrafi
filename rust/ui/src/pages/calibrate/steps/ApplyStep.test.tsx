import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ApplyStep } from './ApplyStep'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import * as api from '@/lib/api'
import { loadReminderMonths } from '@/lib/reminder'
import { resetMockBackend } from '@/lib/mock'
import {
  buildVerification,
  createDraft,
  createMockSurveyEngine,
  saveRefineRecord,
  STEP_INDEX,
  type SavedRoomProfile,
  type SurveyState,
} from '@/lib/survey'
import type { CorrectionSnapshot } from '@/types'

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  profileList: vi.fn(),
  profileActivate: vi.fn(),
  restoreProfileVersion: vi.fn(),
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

function renderStep(patch: Partial<SurveyState> = {}, onRefine?: () => void) {
  const engine = createMockSurveyEngine({ persist: false })
  const state: SurveyState = {
    ...engine.getState(),
    stepIndex: STEP_INDEX.apply,
    ...patch,
  }
  render(
    <AppearanceProvider>
      <ApplyStep state={state} engine={engine} onRefine={onRefine} />
    </AppearanceProvider>,
  )
  return engine
}

/** A seat check whose RMS is higher than before the correction. */
const worseVerification = { ...buildVerification('fail'), rmsBeforeDb: 2.8, rmsAfterDb: 3.4 }

describe('ApplyStep', () => {
  beforeEach(() => {
    window.localStorage.clear()
    resetMockBackend()
    vi.mocked(api.profileList).mockReset().mockResolvedValue({ profiles: [], activeId: null })
    vi.mocked(api.profileActivate)
      .mockReset()
      .mockResolvedValue({} as never)
    vi.mocked(api.restoreProfileVersion)
      .mockReset()
      .mockResolvedValue({} as never)
    vi.mocked(api.getCorrection).mockReset().mockResolvedValue(correctionSnapshot())
    vi.mocked(api.setCorrection).mockReset().mockResolvedValue(correctionSnapshot())
  })

  it('shows the apply stages and the profile without any toggles', () => {
    renderStep()
    expect(screen.queryAllByRole('checkbox')).toHaveLength(0)
    expect(screen.getByRole('heading', { name: 'Applying' })).toBeInTheDocument()
    const stages = screen.getByRole('list', { name: 'Apply progress' })
    expect(stages).toHaveTextContent('Saving')
    expect(stages).toHaveTextContent('Activating')
    expect(stages).toHaveTextContent('Verifying at the seat')
    expect(
      screen.getByText('Hold the mic at your main seat. One sweep plays through the new filter.'),
    ).toBeInTheDocument()
  })

  it('saves and checks on arrival once a design exists', () => {
    const engine = createMockSurveyEngine({ persist: false })
    const saveAndVerify = vi.spyOn(engine, 'saveAndVerify').mockImplementation(() => undefined)
    const state: SurveyState = {
      ...engine.getState(),
      stepIndex: STEP_INDEX.apply,
      design: {} as SurveyState['design'],
    }
    const { rerender } = render(<ApplyStep state={state} engine={engine} />)
    rerender(<ApplyStep state={{ ...state }} engine={engine} />)
    expect(saveAndVerify).toHaveBeenCalledTimes(1)
  })

  it('keeps the previous filter by default when the new one measured worse', async () => {
    vi.mocked(api.profileList).mockResolvedValue({
      profiles: [],
      activeId: 'room-previous',
    })
    renderStep({ savedProfile, verification: worseVerification })

    expect(screen.getByText('The new filter measured worse')).toBeInTheDocument()
    expect(
      screen.getByText(
        'At your seat it is 0.6 dB further from the target than your previous filter.',
      ),
    ).toBeInTheDocument()
    await waitFor(() => expect(api.profileActivate).toHaveBeenCalledWith('room-previous'))
    expect(api.setCorrection).not.toHaveBeenCalled()
    expect(screen.getByRole('radio', { name: /Keep previous filter/ })).toHaveAttribute(
      'aria-checked',
      'true',
    )
  })

  it('restores the previous document when a refine measures worse', async () => {
    vi.mocked(api.profileList).mockResolvedValue({
      profiles: [],
      activeId: 'room-new',
    })
    renderStep({
      savedProfile,
      verification: worseVerification,
      refine: { profileId: 'room-new', kept: 5 },
    })
    await waitFor(() =>
      expect(api.restoreProfileVersion).toHaveBeenCalledWith('room-new', 'previous'),
    )
    expect(api.setCorrection).not.toHaveBeenCalledWith(expect.objectContaining({ enabled: false }))
    expect(api.profileActivate).not.toHaveBeenCalled()
  })

  it('switches a refine back to the refined filter when Use new filter is chosen', async () => {
    const user = userEvent.setup()
    vi.mocked(api.profileList).mockResolvedValue({
      profiles: [],
      activeId: 'room-new',
    })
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

  it('turns Correction off when there is no previous filter to keep', async () => {
    renderStep({ savedProfile, verification: worseVerification })
    await waitFor(() =>
      expect(api.setCorrection).toHaveBeenCalledWith(expect.objectContaining({ enabled: false })),
    )
    expect(api.profileActivate).not.toHaveBeenCalled()
  })

  it('activates the new filter when it is chosen anyway', async () => {
    const user = userEvent.setup()
    renderStep({ savedProfile, verification: worseVerification })

    await user.click(screen.getByRole('radio', { name: 'Use new filter' }))

    await waitFor(() => expect(api.profileActivate).toHaveBeenCalledWith('room-new'))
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
    expect(screen.getByText('Correction on · Living-room warm · Normal')).toBeInTheDocument()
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
    expect(screen.getByText('Refine stays on the profile in Calibrate.')).toBeInTheDocument()
  })

  it('hides the Refine button when nothing was kept to refine', () => {
    renderStep({ savedProfile, verification: buildVerification('pass'), accepted: true }, vi.fn())
    expect(screen.queryByTestId('all-set-refine')).toBeNull()
  })
})
