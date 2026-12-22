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
  trusted: false,
  permission: 'override',
  active: false,
  platform: 'macos',
  ...overrides,
})

const TEXT =
  "The volume keys don't reach Neutrafi. macOS needs you to allow it in System & App Protection Override."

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
    render(<VolumeKeysNotice />)
    expect(await screen.findByTestId('volume-keys-notice')).toHaveTextContent(TEXT)
    expect(screen.getAllByRole('listitem')).toHaveLength(4)
    fireEvent.click(screen.getByRole('button', { name: 'Allow' }))
    await waitFor(() => expect(requestVolumeKeys).toHaveBeenCalledOnce())
    fireEvent.click(screen.getByRole('button', { name: 'Later' }))
    expect(screen.queryByTestId('volume-keys-notice')).not.toBeInTheDocument()
  })

  it('stays hidden while onboarding is still asking', async () => {
    resetOnboarding({ wizardDone: false })
    render(<VolumeKeysNotice />)
    await waitFor(() => expect(getMediaKeysStatus).toHaveBeenCalled())
    expect(screen.queryByTestId('volume-keys-notice')).not.toBeInTheDocument()
  })

  it('goes away by itself when access arrives', async () => {
    render(<VolumeKeysNotice />)
    expect(await screen.findByTestId('volume-keys-notice')).toBeInTheDocument()
    act(() => emitStatus(status({ trusted: true, active: true })))
    await waitFor(() => expect(screen.queryByTestId('volume-keys-notice')).not.toBeInTheDocument())
  })

  it('does not show off macOS or when the keys are off', async () => {
    vi.mocked(getMediaKeysStatus).mockResolvedValue(status({ platform: 'windows', trusted: true }))
    const first = render(<VolumeKeysNotice />)
    await waitFor(() => expect(getMediaKeysStatus).toHaveBeenCalled())
    expect(screen.queryByTestId('volume-keys-notice')).not.toBeInTheDocument()
    first.unmount()

    window.sessionStorage.clear()
    vi.mocked(getMediaKeysStatus).mockResolvedValue(status({ enabled: false }))
    render(<VolumeKeysNotice />)
    await waitFor(() => expect(getMediaKeysStatus).toHaveBeenCalledTimes(2))
    expect(screen.queryByTestId('volume-keys-notice')).not.toBeInTheDocument()
  })
})
