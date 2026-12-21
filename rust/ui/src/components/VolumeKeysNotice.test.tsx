import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { hostOpenSystemSettings } from '@/lib/hostApi'
import {
  getMediaKeysStatus,
  subscribeMediaKeysChanges,
  type MediaKeysStatus,
} from '@/lib/volumeApi'
import { resetOnboarding } from '@/onboarding/onboardingStore'
import { VolumeKeysNotice } from './VolumeKeysNotice'

vi.mock('@/lib/volumeApi', () => ({
  getMediaKeysStatus: vi.fn(),
  subscribeMediaKeysChanges: vi.fn(),
}))

vi.mock('@/lib/hostApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/hostApi')>()),
  hostOpenSystemSettings: vi.fn(),
}))

const status = (overrides: Partial<MediaKeysStatus> = {}): MediaKeysStatus => ({
  enabled: true,
  trusted: false,
  active: false,
  platform: 'macos',
  ...overrides,
})

const TEXT =
  "The volume keys don't reach Neutrafi. macOS needs you to allow it again in Accessibility. If Neutrafi is already on there, switch it off and on."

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
    vi.mocked(hostOpenSystemSettings).mockReset().mockResolvedValue(undefined)
  })

  it('shows the lost-access notice with settings and Later buttons', async () => {
    render(<VolumeKeysNotice />)
    expect(await screen.findByTestId('volume-keys-notice')).toHaveTextContent(TEXT)
    fireEvent.click(screen.getByRole('button', { name: 'Open Accessibility settings' }))
    await waitFor(() => expect(hostOpenSystemSettings).toHaveBeenCalledWith('accessibility'))
    fireEvent.click(screen.getByRole('button', { name: 'Later' }))
    expect(screen.queryByTestId('volume-keys-notice')).not.toBeInTheDocument()
  })

  it('stays hidden while onboarding is still asking', async () => {
    resetOnboarding({ wizardDone: false })
    render(<VolumeKeysNotice />)
    await waitFor(() => expect(getMediaKeysStatus).toHaveBeenCalled())
    expect(screen.queryByTestId('volume-keys-notice')).not.toBeInTheDocument()
  })

  it('goes away by itself when Accessibility trust arrives', async () => {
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
