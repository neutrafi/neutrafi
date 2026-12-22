import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  getMediaKeysStatus,
  requestVolumeKeys,
  setMediaKeysTakeOver,
  subscribeMediaKeysChanges,
  type MediaKeysStatus,
} from '@/lib/volumeApi'
import { VolumeKeysRow } from './VolumeKeysRow'

vi.mock('@/lib/volumeApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/volumeApi')>()),
  getMediaKeysStatus: vi.fn(),
  requestVolumeKeys: vi.fn(),
  setMediaKeysEnabled: vi.fn(),
  setMediaKeysTakeOver: vi.fn(),
  subscribeMediaKeysChanges: vi.fn(),
}))

const status = (overrides: Partial<MediaKeysStatus>): MediaKeysStatus => ({
  enabled: true,
  takeOver: false,
  trusted: true,
  permission: 'inputMonitoring',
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
      'allow it in Input Monitoring',
    )
    expect(screen.getAllByRole('listitem')).toHaveLength(3)
    expect(screen.getByTestId('volume-keys-switch')).toBeChecked()
    fireEvent.click(allow)
    expect(await screen.findByText(/^On\./)).toBeInTheDocument()
    expect(requestVolumeKeys).toHaveBeenCalledOnce()
  })

  it('takes the keys over only on request, with the larger permission', async () => {
    vi.mocked(getMediaKeysStatus).mockResolvedValue(status({}))
    vi.mocked(setMediaKeysTakeOver).mockResolvedValue(
      status({ takeOver: true, trusted: false, permission: 'override' }),
    )
    render(<VolumeKeysRow />)
    expect(await screen.findByTestId('volume-keys-status')).toHaveTextContent(
      'macOS changes the volume of outputs that have their own',
    )
    const takeOver = screen.getByTestId('volume-keys-take-over')
    expect(takeOver).not.toBeChecked()
    fireEvent.click(takeOver)
    await waitFor(() => expect(setMediaKeysTakeOver).toHaveBeenCalledWith(true))
    expect(
      await screen.findByText(/macOS needs you to allow it in System & App Protection Override/),
    ).toBeInTheDocument()
    expect(screen.getByTestId('volume-keys-allow')).toBeInTheDocument()
    expect(screen.getAllByRole('listitem')).toHaveLength(4)
    // Listening goes on meanwhile.
    expect(screen.getByTestId('volume-keys-status')).toHaveTextContent(/^On\. macOS changes/)

    act(() => emitStatus(status({ takeOver: true, permission: 'override' })))
    expect(await screen.findByText(/^On\. The volume keys change Neutrafi/)).toBeInTheDocument()
    expect(screen.queryByTestId('volume-keys-allow')).not.toBeInTheDocument()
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
    vi.mocked(getMediaKeysStatus).mockResolvedValue(status({ platform: 'windows', takeOver: true }))
    render(<VolumeKeysRow />)
    expect(
      await screen.findByText(
        /watches the volume keys with a keyboard hook and reads no other keys/,
      ),
    ).toBeInTheDocument()
    expect(screen.queryByTestId('volume-keys-take-over')).not.toBeInTheDocument()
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
