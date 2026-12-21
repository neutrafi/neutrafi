import { render, screen, waitFor } from '@testing-library/react'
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

  it('disables Verify now and says why', async () => {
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
            onTabChange={() => {}}
            sampleRate={48000}
          />
        </CorrectionProvider>
      </AppearanceProvider>,
    )
    await waitFor(() => expect(screen.getByRole('button', { name: 'Verify now' })).toBeDisabled())
    expect(screen.getByText(ROOM_MEASUREMENT_UNAVAILABLE)).toBeInTheDocument()
  })
})
