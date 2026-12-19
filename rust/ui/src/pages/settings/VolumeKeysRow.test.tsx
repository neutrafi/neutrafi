import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { getMediaKeysStatus, type MediaKeysStatus } from '@/lib/volumeApi'
import { VolumeKeysRow } from './VolumeKeysRow'

vi.mock('@/lib/volumeApi', () => ({
  getMediaKeysStatus: vi.fn(),
  setMediaKeysEnabled: vi.fn(),
}))

const status = (overrides: Partial<MediaKeysStatus>): MediaKeysStatus => ({
  enabled: true,
  trusted: true,
  active: true,
  platform: 'macos',
  ...overrides,
})

describe('VolumeKeysRow', () => {
  it('offers Accessibility settings while macOS access is missing', async () => {
    vi.mocked(getMediaKeysStatus).mockResolvedValue(status({ trusted: false, active: false }))
    render(<VolumeKeysRow />)
    expect(await screen.findByTestId('open-accessibility')).toBeInTheDocument()
    expect(screen.getByTestId('volume-keys-status')).toHaveTextContent('Needs Accessibility')
    expect(screen.getByRole('switch')).toBeChecked()
  })

  it('shows no button once the tap is active', async () => {
    vi.mocked(getMediaKeysStatus).mockResolvedValue(status({}))
    render(<VolumeKeysRow />)
    expect(await screen.findByText(/^On\./)).toBeInTheDocument()
    expect(screen.queryByTestId('open-accessibility')).not.toBeInTheDocument()
  })

  it('says on Windows that a keyboard hook reads only the volume keys', async () => {
    vi.mocked(getMediaKeysStatus).mockResolvedValue(status({ platform: 'windows' }))
    render(<VolumeKeysRow />)
    expect(
      await screen.findByText(
        /watches the volume keys with a keyboard hook and reads no other keys/,
      ),
    ).toBeInTheDocument()
  })

  it('hides the switch on Linux', async () => {
    vi.mocked(getMediaKeysStatus).mockResolvedValue(
      status({ platform: 'linux', enabled: false, trusted: false, active: false }),
    )
    render(<VolumeKeysRow />)
    expect(await screen.findByText(/Linux has no system-wide way/)).toBeInTheDocument()
    expect(screen.queryByRole('switch')).not.toBeInTheDocument()
  })
})
