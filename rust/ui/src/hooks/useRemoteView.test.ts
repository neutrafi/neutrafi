import { act, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import * as remote from '@/lib/remoteViewApi'
import type { RemoteViewSpec } from '@/lib/remoteView'
import { usePublishRemoteView } from './useRemoteView'

vi.mock('@/lib/remoteViewApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/remoteViewApi')>()),
  remoteViewPublish: vi.fn().mockResolvedValue(undefined),
}))

const view = (status: string): RemoteViewSpec => ({
  view: 'measure',
  actions: ['skip'],
  data: { title: 'Measure', status },
})

describe('usePublishRemoteView', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    vi.mocked(remote.remoteViewPublish).mockClear()
  })
  afterEach(() => vi.useRealTimers())

  it('sends a view once and coalesces quick changes to the newest', () => {
    const { rerender } = renderHook(({ spec }) => usePublishRemoteView(spec, true), {
      initialProps: { spec: view('a') },
    })
    act(() => void vi.advanceTimersByTime(0))
    expect(remote.remoteViewPublish).toHaveBeenCalledTimes(1)

    rerender({ spec: view('b') })
    rerender({ spec: view('c') })
    act(() => void vi.advanceTimersByTime(300))
    expect(remote.remoteViewPublish).toHaveBeenCalledTimes(2)
    expect(remote.remoteViewPublish).toHaveBeenLastCalledWith('measure', ['skip'], {
      title: 'Measure',
      status: 'c',
    })

    rerender({ spec: view('c') })
    act(() => void vi.advanceTimersByTime(300))
    expect(remote.remoteViewPublish).toHaveBeenCalledTimes(2)
  })

  it('sends the same view again after a step that published its own', () => {
    const { rerender } = renderHook(({ spec }) => usePublishRemoteView(spec, true), {
      initialProps: { spec: view('a') as RemoteViewSpec | null },
    })
    act(() => void vi.advanceTimersByTime(0))
    rerender({ spec: null })
    rerender({ spec: view('a') })
    act(() => void vi.advanceTimersByTime(300))
    expect(remote.remoteViewPublish).toHaveBeenCalledTimes(2)
  })

  it('sends nothing while off', () => {
    renderHook(() => usePublishRemoteView(view('a'), false))
    act(() => void vi.advanceTimersByTime(300))
    expect(remote.remoteViewPublish).not.toHaveBeenCalled()
  })
})
