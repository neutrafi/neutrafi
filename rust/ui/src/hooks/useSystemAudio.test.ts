import { renderHook, waitFor } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import * as api from '@/lib/api'
import type { AudioStatus } from '../types'
import { useSystemAudio } from './useSystemAudio'

const status = (overrides: Partial<AudioStatus> = {}): AudioStatus => ({
  running: false,
  sampleRate: 0,
  bufferFrames: 0,
  message: '',
  ...overrides,
})

describe('useSystemAudio', () => {
  afterEach(() => vi.restoreAllMocks())

  it('shows why a start that no window asked for failed, until it is settled', async () => {
    const read = vi.spyOn(api, 'audioStatus')
    read.mockResolvedValue(status({ startError: 'No default output.' }))
    const first = renderHook(() => useSystemAudio())
    await waitFor(() => expect(first.result.current.error).toBe('No default output.'))
    first.unmount()

    read.mockResolvedValue(status({ startError: null }))
    const second = renderHook(() => useSystemAudio())
    await waitFor(() => expect(second.result.current.error).toBeNull())
  })

  it('is busy while a start that no window asked for is under way', async () => {
    const waiting = status({ starting: true, message: 'Waiting for permission.' })
    vi.spyOn(api, 'audioStatus').mockResolvedValue(waiting)
    const { result } = renderHook(() => useSystemAudio())
    await waitFor(() => expect(result.current.busy).toBe(true))
    expect(result.current.audio.message).toBe('Waiting for permission.')
  })
})
