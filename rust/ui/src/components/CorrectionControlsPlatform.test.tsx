import { render, screen, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { CorrectionControls } from './CorrectionControls'
import { CorrectionProvider } from '@/hooks/useCorrection'
import * as hostApi from '@/lib/hostApi'
import { resetMockBackend } from '@/lib/mock'

vi.mock('@/lib/hostApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/hostApi')>()),
  hostPermissions: vi.fn(),
}))

describe('CorrectionControls without live correction', () => {
  it('disables the switch and states the one reason', async () => {
    resetMockBackend()
    vi.mocked(hostApi.hostPermissions).mockResolvedValue({
      microphone: 'notDetermined',
      systemAudio: 'notDetermined',
      platform: 'linux',
      canOpenSettings: false,
      liveCorrection: false,
    } as unknown as hostApi.HostPermissions)
    render(
      <CorrectionProvider enabled={false} onEnabledChange={() => {}}>
        <CorrectionControls />
      </CorrectionProvider>,
    )

    await waitFor(() =>
      expect(screen.getByText('Live correction runs on macOS in this build.')).toBeInTheDocument(),
    )
    expect(screen.getByRole('switch', { name: 'Correction' })).toBeDisabled()
    expect(screen.queryByTestId('audio-start')).not.toBeInTheDocument()
  })
})
