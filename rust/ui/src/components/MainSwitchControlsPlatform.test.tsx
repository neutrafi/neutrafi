import { render, screen, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { MainSwitchControls } from './MainSwitchControls'
import { CorrectionProvider } from '@/hooks/useCorrection'
import * as hostApi from '@/lib/hostApi'
import { resetMockBackend } from '@/lib/mock'

vi.mock('@/lib/hostApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/hostApi')>()),
  hostPermissions: vi.fn(),
}))

describe('MainSwitchControls without live correction', () => {
  it('disables the switch and states the one reason', async () => {
    resetMockBackend()
    vi.mocked(hostApi.hostPermissions).mockResolvedValue({
      microphone: 'notDetermined',
      systemAudio: 'notDetermined',
      platform: 'win',
      canOpenSettings: false,
      liveCorrection: false,
      roomMeasurement: false,
    } as unknown as hostApi.HostPermissions)
    render(
      <CorrectionProvider enabled={false} onEnabledChange={() => {}}>
        <MainSwitchControls />
      </CorrectionProvider>,
    )

    await waitFor(() =>
      expect(screen.getByText(hostApi.LIVE_CORRECTION_UNAVAILABLE)).toBeInTheDocument(),
    )
    expect(screen.getByRole('switch', { name: 'Neutrafi' })).toBeDisabled()
    expect(screen.queryByTestId('audio-start')).not.toBeInTheDocument()
  })
})
