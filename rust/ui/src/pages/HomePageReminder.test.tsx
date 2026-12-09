import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { CorrectionProvider } from '@/hooks/useCorrection'
import * as api from '@/lib/api'
import { defaultSettings } from '@/lib/eq'
import { resetMockBackend } from '@/lib/mock'
import { addMonths, readSnoozedUntil } from '@/lib/reminder'
import { DEFAULT_TARGET_VALUES } from '@/lib/target'
import type { AppTabId } from '@/components/TabBar'
import type { Profile } from '@/types'
import { HomePage, ReMeasureNotice } from './HomePage'

const NOTICE = 'It has been 4 months since you measured Living room. Rooms and speakers drift.'

function roomProfile(id: string, measuredAt: Date): Profile {
  return {
    schemaVersion: 1,
    kind: 'neutrafi.profile',
    id,
    name: 'Living room',
    output: { platform: 'any', deviceUid: 'any', sampleRate: 48000, channelMap: ['L', 'R'] },
    correction: {
      mode: 'room',
      profileId: id,
      path: `room/${id}/profile.json`,
      sha256: 'a'.repeat(64),
    },
    tone: { target: { preset: 'preference' }, userEq: defaultSettings() },
    safety: { headroomDb: 3, autoGain: true, limiterCeilingDbfs: -0.3 },
    latencyMode: 'zeroLatency',
    provenance: [
      {
        source: `room/${id}/profile.json`,
        licence: 'user-supplied measurement; source terms apply',
        retrievedAt: measuredAt.toISOString(),
        sha256: 'a'.repeat(64),
      },
    ],
  }
}

function renderHome(onTabChange: (tab: AppTabId) => void) {
  render(
    <AppearanceProvider>
      <CorrectionProvider enabled onEnabledChange={() => {}}>
        <HomePage
          settings={defaultSettings()}
          correction={null}
          targetValues={DEFAULT_TARGET_VALUES}
          targetPoints={[]}
          targetPreset="preference"
          profileName="Living room"
          profileMeta="Speaker & room"
          onTabChange={onTabChange}
          sampleRate={48000}
        />
      </CorrectionProvider>
    </AppearanceProvider>,
  )
}

describe('re-measure reminder', () => {
  beforeEach(() => {
    resetMockBackend()
    window.localStorage.clear()
  })

  it('shows the notice once the reminder falls due and Measure again opens Calibrate', async () => {
    const onMeasureAgain = vi.fn()
    render(
      <ReMeasureNotice
        profile={roomProfile('room-living-room', addMonths(new Date(), -4))}
        onMeasureAgain={onMeasureAgain}
      />,
    )
    expect(screen.getByText(NOTICE)).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Measure again' }))
    expect(onMeasureAgain).toHaveBeenCalledTimes(1)
  })

  it('Later snoozes the reminder for a week and hides the notice', () => {
    render(
      <ReMeasureNotice
        profile={roomProfile('room-living-room', addMonths(new Date(), -4))}
        onMeasureAgain={() => {}}
      />,
    )
    fireEvent.click(screen.getByRole('button', { name: 'Later' }))
    expect(screen.queryByTestId('re-measure-notice')).toBeNull()
    const snoozed = readSnoozedUntil()
    expect(snoozed).not.toBeNull()
    expect(snoozed?.getTime()).toBeGreaterThan(Date.now())
  })

  it('stays quiet before the reminder period is over', () => {
    render(
      <ReMeasureNotice
        profile={roomProfile('room-living-room', addMonths(new Date(), -1))}
        onMeasureAgain={() => {}}
      />,
    )
    expect(screen.queryByTestId('re-measure-notice')).toBeNull()
  })

  it('reads the active profile and links to Calibrate the way Home does', async () => {
    const saved = roomProfile('room-living-room', addMonths(new Date(), -4))
    await api.profileSave(saved)
    await api.profileActivate(saved.id)
    const onTabChange = vi.fn()
    renderHome(onTabChange)
    expect(await screen.findByText(NOTICE)).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Measure again' }))
    expect(onTabChange).toHaveBeenCalledWith('calibrate')
  })
})
