import { act, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  getMediaKeysStatus,
  subscribeMediaKeysChanges,
  type MediaKeysStatus,
} from '@/lib/volumeApi'
import { useMediaKeysStatus } from './useMediaKeysStatus'

vi.mock('@/lib/volumeApi', () => ({
  getMediaKeysStatus: vi.fn(),
  subscribeMediaKeysChanges: vi.fn(),
}))

const status = (overrides: Partial<MediaKeysStatus> = {}): MediaKeysStatus => ({
  enabled: true,
  takeOver: true,
  trusted: false,
  permission: 'override',
  active: false,
  platform: 'macos',
  ...overrides,
})

describe('useMediaKeysStatus', () => {
  let emitStatus: (status: MediaKeysStatus) => void = () => {}

  beforeEach(() => {
    vi.mocked(getMediaKeysStatus).mockReset().mockResolvedValue(status())
    vi.mocked(subscribeMediaKeysChanges)
      .mockReset()
      .mockImplementation(async (onChange) => {
        emitStatus = onChange
        return () => {}
      })
  })

  it('loads the status and follows media-keys://changed', async () => {
    const { result } = renderHook(() => useMediaKeysStatus())
    await waitFor(() => expect(result.current.status?.trusted).toBe(false))

    act(() => emitStatus(status({ trusted: true, active: true })))
    expect(result.current.status?.trusted).toBe(true)
    expect(result.current.status?.active).toBe(true)
  })

  it('refreshes on window focus', async () => {
    const { result } = renderHook(() => useMediaKeysStatus())
    await waitFor(() => expect(getMediaKeysStatus).toHaveBeenCalledTimes(1))
    vi.mocked(getMediaKeysStatus).mockResolvedValue(status({ trusted: true, active: true }))
    act(() => {
      window.dispatchEvent(new Event('focus'))
    })
    await waitFor(() => expect(result.current.status?.trusted).toBe(true))
  })
})
