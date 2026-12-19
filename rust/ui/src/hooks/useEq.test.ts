import { renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useEq } from './useEq'
import * as api from '@/lib/api'
import { defaultUiState } from '@/lib/eq'

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  getState: vi.fn(),
  audioStatus: vi.fn(async () => ({
    running: false,
    sampleRate: 0,
    bufferFrames: 0,
    message: 'Preview only',
  })),
}))

describe('useEq load', () => {
  beforeEach(() => {
    vi.mocked(api.getState).mockReset()
  })

  it('keeps the load error with its message and clears it on retry', async () => {
    vi.mocked(api.getState).mockRejectedValueOnce(new Error('EQ file is corrupt'))
    const { result } = renderHook(() => useEq())

    await waitFor(() => expect(result.current.loadError).toBe('EQ file is corrupt'))

    vi.mocked(api.getState).mockResolvedValueOnce(defaultUiState())
    await result.current.refresh()
    await waitFor(() => expect(result.current.loadError).toBeNull())
  })
})
