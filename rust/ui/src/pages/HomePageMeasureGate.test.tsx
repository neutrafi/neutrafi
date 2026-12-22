import { render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { CorrectionProvider } from '@/hooks/useCorrection'
import * as hostApi from '@/lib/hostApi'
import { defaultSettings } from '@/lib/eq'
import { ROOM_MEASUREMENT_UNAVAILABLE } from '@/lib/measureApi'
import { resetMockBackend } from '@/lib/mock'
import { DEFAULT_TARGET_VALUES } from '@/lib/target'
import { HomePage } from './HomePage'

vi.mock('@/lib/hostApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/hostApi')>()),
  hostPermissions: vi.fn(),
}))

const ROOM_KEY = 'neutrafi.survey.room-profile.v1'

describe('Home room measurement on a system without it', () => {
  beforeEach(() => {
    resetMockBackend()
    vi.mocked(hostApi.hostPermissions).mockResolvedValue({
      microphone: 'notDetermined',
      systemAudio: 'notDetermined',
      platform: 'linux',
      canOpenSettings: false,
      liveCorrection: false,
      roomMeasurement: false,
    } as unknown as hostApi.HostPermissions)
  })

  it('offers Measure without a measured room and Verify with one, and says why neither works', async () => {
    const home = (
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
            onTabChange={() => {}}
            sampleRate={48000}
          />
        </CorrectionProvider>
      </AppearanceProvider>
    )
    const strip = () => within(screen.getByTestId('home-room-strip')).getByRole('button')
    window.localStorage.removeItem(ROOM_KEY)
    const view = render(home)
    await waitFor(() => expect(strip()).toBeDisabled())
    expect(strip()).toHaveTextContent('Measure')
    expect(screen.getByText(ROOM_MEASUREMENT_UNAVAILABLE)).toBeInTheDocument()
    view.unmount()

    window.localStorage.setItem(ROOM_KEY, JSON.stringify({ version: 1, verifiedAt: Date.now() }))
    render(home)
    await waitFor(() => expect(strip()).toBeDisabled())
    expect(strip()).toHaveTextContent('Verify')
    window.localStorage.removeItem(ROOM_KEY)
  })
})
