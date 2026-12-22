import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  getMediaKeysStatus,
  requestVolumeKeys,
  subscribeMediaKeysChanges,
  type MediaKeysStatus,
} from '@/lib/volumeApi'
import { VolumeKeysRow } from './VolumeKeysRow'

vi.mock('@/lib/volumeApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/volumeApi')>()),
  getMediaKeysStatus: vi.fn(),
  requestVolumeKeys: vi.fn(),
  setMediaKeysEnabled: vi.fn(),
  subscribeMediaKeysChanges: vi.fn(),
}))

const status = (overrides: Partial<MediaKeysStatus>): MediaKeysStatus => ({
  enabled: true,
  trusted: true,
  permission: 'deviceControl',
  active: true,
  platform: 'macos',
  ...overrides,
})

describe('VolumeKeysRow', () => {
  let emitStatus: (status: MediaKeysStatus) => void = () => {}

  beforeEach(() => {
    vi.mocked(subscribeMediaKeysChanges)
      .mockReset()
      .mockImplementation(async (onChange) => {
        emitStatus = onChange
        return () => {}
      })
  })

  it('explains the permission and asks for it while macOS access is missing', async () => {
    vi.mocked(getMediaKeysStatus).mockResolvedValue(status({ trusted: false, active: false }))
    render(<VolumeKeysRow />)
    vi.mocked(requestVolumeKeys).mockResolvedValue(status({}))
    const allow = await screen.findByTestId('volume-keys-allow')
    expect(screen.getByTestId('volume-keys-status')).toHaveTextContent(
      'allow it in Device Control and Data Access',
    )
    expect(screen.getAllByRole('listitem')).toHaveLength(2)
    expect(screen.getByRole('switch')).toBeChecked()
    fireEvent.click(allow)
    expect(await screen.findByText(/^On\./)).toBeInTheDocument()
    expect(requestVolumeKeys).toHaveBeenCalledOnce()
  })

  it('follows media-keys://changed without polling', async () => {
    vi.mocked(getMediaKeysStatus).mockResolvedValue(status({ trusted: false, active: false }))
    render(<VolumeKeysRow />)
    expect(await screen.findByTestId('volume-keys-allow')).toBeInTheDocument()
    await waitFor(() => expect(subscribeMediaKeysChanges).toHaveBeenCalled())

    act(() => emitStatus(status({ trusted: true, active: true })))
    expect(await screen.findByText(/^On\./)).toBeInTheDocument()
    expect(screen.queryByTestId('volume-keys-allow')).not.toBeInTheDocument()
  })

  it('shows no button once the tap is active', async () => {
    vi.mocked(getMediaKeysStatus).mockResolvedValue(status({}))
    render(<VolumeKeysRow />)
    expect(await screen.findByText(/^On\./)).toBeInTheDocument()
    expect(screen.queryByTestId('volume-keys-allow')).not.toBeInTheDocument()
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
