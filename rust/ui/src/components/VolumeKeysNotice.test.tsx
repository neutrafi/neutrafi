import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  getMediaKeysStatus,
  requestVolumeKeys,
  subscribeMediaKeysChanges,
  type MediaKeysStatus,
} from '@/lib/volumeApi'
import { resetOnboarding } from '@/onboarding/onboardingStore'
import { VolumeKeysNotice } from './VolumeKeysNotice'

vi.mock('@/lib/volumeApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/volumeApi')>()),
  getMediaKeysStatus: vi.fn(),
  requestVolumeKeys: vi.fn(),
  subscribeMediaKeysChanges: vi.fn(),
}))

const status = (overrides: Partial<MediaKeysStatus> = {}): MediaKeysStatus => ({
  enabled: true,
  takeOver: false,
  trusted: false,
  permission: 'inputMonitoring',
  active: false,
  platform: 'macos',
  ...overrides,
})

const TEXT =
  'This output has no volume of its own, and the volume keys don’t reach Neutrafi. macOS needs you to allow it in Input Monitoring.'

describe('VolumeKeysNotice', () => {
  let emitStatus: (status: MediaKeysStatus) => void = () => {}

  beforeEach(() => {
    window.sessionStorage.clear()
    window.localStorage.clear()
    resetOnboarding({ wizardDone: true })
    vi.mocked(getMediaKeysStatus).mockReset().mockResolvedValue(status())
    vi.mocked(subscribeMediaKeysChanges)
      .mockReset()
      .mockImplementation(async (onChange) => {
        emitStatus = onChange
        return () => {}
      })
    vi.mocked(requestVolumeKeys).mockReset().mockResolvedValue(status())
  })

  it('explains the way back, asks on Allow and hides on Later', async () => {
    render(<VolumeKeysNotice ownVolume={false} />)
    expect(await screen.findByTestId('volume-keys-notice')).toHaveTextContent(TEXT)
    expect(screen.getAllByRole('listitem')).toHaveLength(3)
    fireEvent.click(screen.getByRole('button', { name: 'Allow' }))
    await waitFor(() => expect(requestVolumeKeys).toHaveBeenCalledOnce())
    fireEvent.click(screen.getByRole('button', { name: 'Later' }))
    expect(screen.queryByTestId('volume-keys-notice')).not.toBeInTheDocument()
  })

  it('leaves an output with its own volume to macOS, unless Neutrafi must take the keys', async () => {
    const { rerender } = render(<VolumeKeysNotice ownVolume />)
    await waitFor(() => expect(getMediaKeysStatus).toHaveBeenCalled())
    expect(screen.queryByTestId('volume-keys-notice')).not.toBeInTheDocument()
    act(() => emitStatus(status({ takeOver: true, permission: 'override', active: true })))
    rerender(<VolumeKeysNotice ownVolume />)
    expect(await screen.findByTestId('volume-keys-notice')).toHaveTextContent(
      'Neutrafi cannot take over the volume keys. macOS needs you to allow it in System & App Protection Override.',
    )
  })

  it('stays hidden while onboarding is still asking', async () => {
    resetOnboarding({ wizardDone: false })
    render(<VolumeKeysNotice ownVolume={false} />)
    await waitFor(() => expect(getMediaKeysStatus).toHaveBeenCalled())
    expect(screen.queryByTestId('volume-keys-notice')).not.toBeInTheDocument()
  })

  it('goes away by itself when access arrives', async () => {
    render(<VolumeKeysNotice ownVolume={false} />)
    expect(await screen.findByTestId('volume-keys-notice')).toBeInTheDocument()
    act(() => emitStatus(status({ trusted: true, active: true })))
    await waitFor(() => expect(screen.queryByTestId('volume-keys-notice')).not.toBeInTheDocument())
  })

  it('does not show off macOS or when the keys are off', async () => {
    vi.mocked(getMediaKeysStatus).mockResolvedValue(status({ platform: 'windows', trusted: true }))
    const first = render(<VolumeKeysNotice ownVolume={false} />)
    await waitFor(() => expect(getMediaKeysStatus).toHaveBeenCalled())
    expect(screen.queryByTestId('volume-keys-notice')).not.toBeInTheDocument()
    first.unmount()

    window.sessionStorage.clear()
    vi.mocked(getMediaKeysStatus).mockResolvedValue(status({ enabled: false }))
    render(<VolumeKeysNotice ownVolume={false} />)
    await waitFor(() => expect(getMediaKeysStatus).toHaveBeenCalledTimes(2))
    expect(screen.queryByTestId('volume-keys-notice')).not.toBeInTheDocument()
  })
})
