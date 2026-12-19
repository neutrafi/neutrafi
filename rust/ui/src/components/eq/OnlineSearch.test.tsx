import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getConfig } from '@/lib/configApi'
import type { ConfigSnapshot } from '@/lib/configTypes'
import * as online from '@/lib/eqOnlineApi'
import { NO_SOURCE_REASON } from '@/lib/eqOnlineApi'
import { OnlineSearch } from './OnlineSearch'

vi.mock('@/lib/configApi', () => ({ getConfig: vi.fn() }))
vi.mock('@/lib/eqOnlineApi', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/eqOnlineApi')>()
  return {
    ...actual,
    eqOnlineSources: vi.fn(),
    eqOnlineSearch: vi.fn(),
    eqOnlineFetch: vi.fn(),
  }
})

function snapshot(onlineSearch: boolean): ConfigSnapshot {
  return { config: { eq: { online_search: onlineSearch } } } as unknown as ConfigSnapshot
}

const allowedSource: online.OnlineSource = {
  id: 'test',
  name: 'Test source',
  homepage: 'https://example.test',
  licenceNote: 'test only',
  allowed: true,
}

describe('OnlineSearch', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('says why search is off while no source has permission', async () => {
    vi.mocked(online.eqOnlineSources).mockResolvedValue([])
    vi.mocked(getConfig).mockResolvedValue(snapshot(false))
    render(<OnlineSearch onChoose={vi.fn()} />)
    expect(await screen.findByText(NO_SOURCE_REASON)).toBeInTheDocument()
    expect(screen.getByText('File import below still works.')).toBeInTheDocument()
    expect(screen.queryByRole('search')).not.toBeInTheDocument()
  })

  it('searches an allowed source, selects a result and imports it', async () => {
    vi.mocked(online.eqOnlineSources).mockResolvedValue([allowedSource])
    vi.mocked(getConfig).mockResolvedValue(snapshot(true))
    vi.mocked(online.eqOnlineSearch).mockResolvedValue([
      { name: 'Sennheiser HD 650', url: 'https://example.test/hd650.txt' },
      { name: 'Hifiman Sundara', url: 'https://example.test/sundara.txt' },
    ])
    vi.mocked(online.eqOnlineFetch).mockResolvedValue({
      name: 'Sennheiser HD 650',
      text: 'Preamp: -6.2 dB',
      preview: {} as online.OnlineEq['preview'],
    })
    const onChoose = vi.fn().mockResolvedValue(undefined)
    render(<OnlineSearch onChoose={onChoose} />)

    fireEvent.change(await screen.findByRole('textbox', { name: 'Headphone name' }), {
      target: { value: 'hd 650' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Search' }))
    expect(await screen.findByRole('list', { name: 'Search results' })).toBeInTheDocument()
    expect(online.eqOnlineSearch).toHaveBeenCalledWith('test', 'hd 650')

    const importButton = screen.getByRole('button', { name: 'Import' })
    expect(importButton).toBeDisabled()
    fireEvent.click(screen.getByRole('button', { name: 'Sennheiser HD 650' }))
    expect(screen.getByRole('button', { name: 'Sennheiser HD 650' })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
    fireEvent.click(importButton)

    await waitFor(() =>
      expect(onChoose).toHaveBeenCalledWith('Preamp: -6.2 dB', 'Sennheiser HD 650.txt'),
    )
    expect(online.eqOnlineFetch).toHaveBeenCalledWith(
      'test',
      'https://example.test/hd650.txt',
      'Sennheiser HD 650',
    )
  })
})
