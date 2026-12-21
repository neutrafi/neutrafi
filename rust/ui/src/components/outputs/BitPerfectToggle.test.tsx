import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getConfig } from '@/lib/configApi'
import { defaultUserConfig, type ConfigSnapshot } from '@/lib/configTypes'
import { BIT_PERFECT_UNAVAILABLE, LIVE_CORRECTION_UNAVAILABLE } from '@/lib/hostApi'
import { setBitPerfectWhenOff } from '@/lib/outputsApi'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { BitPerfectToggle } from './BitPerfectToggle'

vi.mock('@/lib/configApi', () => ({
  getConfig: vi.fn(),
  subscribeConfigChanges: vi.fn(() => Promise.resolve(() => {})),
}))
vi.mock('@/lib/outputsApi', () => ({ setBitPerfectWhenOff: vi.fn() }))
vi.mock('@/hooks/useHostPermissions', () => ({ useHostPermissions: vi.fn() }))

function snapshot(bitPerfectWhenOff: boolean): ConfigSnapshot {
  const config = defaultUserConfig()
  return {
    config: { ...config, outputs: { ...config.outputs, bit_perfect_when_off: bitPerfectWhenOff } },
    path: '/home/tester/.config/neutrafi/config.toml',
    error: null,
    warnings: [],
  }
}

const mac = { liveCorrection: true } as ReturnType<typeof useHostPermissions>
const linux = { liveCorrection: false } as ReturnType<typeof useHostPermissions>
const windows = { liveCorrection: true, bitPerfect: false, platform: 'windows' } as ReturnType<
  typeof useHostPermissions
>

describe('BitPerfectToggle', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.mocked(useHostPermissions).mockReturnValue(mac)
  })

  it('reads on from config.toml', async () => {
    vi.mocked(getConfig).mockResolvedValue(snapshot(true))
    render(<BitPerfectToggle />)
    const toggle = await screen.findByRole('switch', {
      name: 'Bit-perfect when Correction is off',
    })
    await waitFor(() => expect(toggle).toBeChecked())
    expect(toggle).not.toBeDisabled()
  })

  it('reads off by default and saves a change', async () => {
    vi.mocked(getConfig).mockResolvedValue(snapshot(false))
    vi.mocked(setBitPerfectWhenOff).mockResolvedValue(undefined)
    render(<BitPerfectToggle />)
    const toggle = await screen.findByRole('switch', {
      name: 'Bit-perfect when Correction is off',
    })
    await waitFor(() => expect(toggle).not.toBeDisabled())
    expect(toggle).not.toBeChecked()
    fireEvent.click(toggle)
    await waitFor(() => expect(setBitPerfectWhenOff).toHaveBeenCalledWith(true))
    await waitFor(() => expect(toggle).toBeChecked())
  })

  it('is disabled with the reason on Linux and Windows', async () => {
    vi.mocked(useHostPermissions).mockReturnValue(linux)
    vi.mocked(getConfig).mockResolvedValue(snapshot(false))
    render(<BitPerfectToggle />)
    const toggle = await screen.findByRole('switch', {
      name: 'Bit-perfect when Correction is off',
    })
    expect(toggle).toBeDisabled()
    expect(screen.getByText(LIVE_CORRECTION_UNAVAILABLE)).toBeInTheDocument()
    expect(toggle).toHaveAccessibleDescription(LIVE_CORRECTION_UNAVAILABLE)
  })

  it('is disabled on Windows with its own capability reason', async () => {
    vi.mocked(useHostPermissions).mockReturnValue(windows)
    vi.mocked(getConfig).mockResolvedValue(snapshot(false))
    render(<BitPerfectToggle />)
    const toggle = await screen.findByRole('switch', {
      name: 'Bit-perfect when Correction is off',
    })
    expect(toggle).toBeDisabled()
    expect(screen.getByText(BIT_PERFECT_UNAVAILABLE)).toBeInTheDocument()
    expect(toggle).toHaveAccessibleDescription(BIT_PERFECT_UNAVAILABLE)
  })

  it('shows the save error and keeps the old value', async () => {
    vi.mocked(getConfig).mockResolvedValue(snapshot(false))
    vi.mocked(setBitPerfectWhenOff).mockRejectedValue(new Error('Config file is read-only.'))
    render(<BitPerfectToggle />)
    const toggle = await screen.findByRole('switch', {
      name: 'Bit-perfect when Correction is off',
    })
    await waitFor(() => expect(toggle).not.toBeDisabled())
    fireEvent.click(toggle)
    expect(await screen.findByRole('alert')).toHaveTextContent('Config file is read-only.')
    expect(toggle).not.toBeChecked()
  })
})
