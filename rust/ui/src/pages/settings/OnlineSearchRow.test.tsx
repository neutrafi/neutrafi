import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getConfig, setConfigSection, subscribeConfigChanges } from '@/lib/configApi'
import type { ConfigSnapshot } from '@/lib/configTypes'
import * as online from '@/lib/eqOnlineApi'
import { NO_SOURCE_REASON } from '@/lib/eqOnlineApi'
import { OnlineSearchRow } from './OnlineSearchRow'

vi.mock('@/lib/configApi', () => ({
  getConfig: vi.fn(),
  setConfigSection: vi.fn(),
  subscribeConfigChanges: vi.fn(async () => () => {}),
}))
vi.mock('@/lib/eqOnlineApi', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/eqOnlineApi')>()
  return { ...actual, eqOnlineSources: vi.fn() }
})

function snapshot(onlineSearch: boolean): ConfigSnapshot {
  return { config: { eq: { online_search: onlineSearch } } } as unknown as ConfigSnapshot
}

describe('OnlineSearchRow', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.mocked(subscribeConfigChanges).mockResolvedValue(() => {})
  })

  it('disables the switch and says why while the allowlist is empty', async () => {
    vi.mocked(online.eqOnlineSources).mockResolvedValue([])
    vi.mocked(getConfig).mockResolvedValue(snapshot(false))
    render(<OnlineSearchRow />)
    const toggle = await screen.findByTestId('online-search-switch')
    expect(toggle).toBeDisabled()
    expect(toggle).toHaveAttribute('aria-describedby', 'online-search-reason')
    expect(screen.getByText(NO_SOURCE_REASON)).toBeInTheDocument()
    expect(setConfigSection).not.toHaveBeenCalled()
  })

  it('saves the switch under [eq] once a source is allowed', async () => {
    vi.mocked(online.eqOnlineSources).mockResolvedValue([
      { id: 'test', name: 'Test', homepage: '', licenceNote: '', allowed: true },
    ])
    vi.mocked(getConfig).mockResolvedValue(snapshot(false))
    vi.mocked(setConfigSection).mockResolvedValue(snapshot(true))
    render(<OnlineSearchRow />)
    const toggle = await screen.findByTestId('online-search-switch')
    expect(toggle).toBeEnabled()
    fireEvent.click(toggle)
    await waitFor(() =>
      expect(setConfigSection).toHaveBeenCalledWith('eq', { online_search: true }),
    )
    await waitFor(() => expect(screen.getByTestId('online-search-switch')).toBeChecked())
  })

  it('follows an edit of config.toml', async () => {
    vi.mocked(online.eqOnlineSources).mockResolvedValue([
      { id: 'test', name: 'Test', homepage: '', licenceNote: '', allowed: true },
    ])
    vi.mocked(getConfig).mockResolvedValue(snapshot(false))
    let notify: ((next: ConfigSnapshot) => void) | null = null
    vi.mocked(subscribeConfigChanges).mockImplementation(async (onChange) => {
      notify = onChange
      return () => {}
    })
    render(<OnlineSearchRow />)
    const toggle = await screen.findByTestId('online-search-switch')
    expect(toggle).not.toBeChecked()
    await waitFor(() => expect(notify).not.toBeNull())
    act(() => notify?.(snapshot(true)))
    expect(toggle).toBeChecked()
    // An outside edit turns the switch back off without a click.
    act(() => notify?.(snapshot(false)))
    expect(toggle).not.toBeChecked()
  })
})
