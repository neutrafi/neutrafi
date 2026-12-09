import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { CalibrateHub } from './CalibrateHub'
import { createDraft, saveRefineRecord, saveRoomProfile } from '@/lib/survey'

function saveProfile() {
  saveRoomProfile({
    version: 1,
    name: 'Den',
    points: 7,
    activePoints: 7,
    verifiedAt: Date.now(),
    rmsDb: 1.4,
    rt60S: 0.31,
    latencyMs: 2.1,
    safetyGainDb: -4.5,
    stale: false,
    profileId: 'room-den',
  })
}

describe('CalibrateHub Refine', () => {
  beforeEach(() => window.localStorage.clear())

  it('shows Refine on the room profile that kept its survey', async () => {
    const user = userEvent.setup()
    const onNavigate = vi.fn()
    saveProfile()
    saveRefineRecord('room-den', { draft: createDraft() })
    render(<CalibrateHub onNavigate={onNavigate} onDiscardDraft={async () => undefined} />)

    await user.click(screen.getByTestId('hub-refine'))
    expect(onNavigate).toHaveBeenCalledWith('survey-refine')
  })

  it('has no Refine when the profile kept no survey', () => {
    saveProfile()
    render(<CalibrateHub onNavigate={vi.fn()} onDiscardDraft={async () => undefined} />)
    expect(screen.queryByTestId('hub-refine')).toBeNull()
  })
})
