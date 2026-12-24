import { act, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import * as api from '@/lib/api'
import { defaultBand, defaultSettings } from '@/lib/eq'
import { resetMockBackend } from '@/lib/mock'
import { mockState } from '@/lib/mock/mockState'
import { playOn, soundOf } from '@/lib/mock/sounds'
import type { GlobalEq } from '@/types'
import { useEq } from './useEq'

function cut(gainDb: number): GlobalEq {
  const eq = defaultSettings()
  eq.parametric.bands = [{ ...defaultBand(), gainDb }]
  return eq
}

describe('useEq against the engine', () => {
  beforeEach(() => resetMockBackend())

  it('leaves the engine flat after a reset made while A plays', async () => {
    mockState.settings = cut(-9)
    const { result } = renderHook(() => useEq())
    await waitFor(() => expect(result.current.snapshot.settings).toEqual(cut(-9)))

    await act(() => result.current.audition(cut(-2)))
    await act(async () => {
      // What the Reset button does: end the comparison, then reset.
      const ended = result.current.audition(null)
      await result.current.resetAll()
      await ended
    })
    expect(result.current.snapshot.settings).toEqual(defaultSettings())
    expect(mockState.settings).toEqual(defaultSettings())
  })

  it('keeps edits made while the entry is recorded', async () => {
    const { result } = renderHook(() => useEq())
    await waitFor(() => expect(result.current.toast.text).not.toBe('Loading…'))
    await act(async () => {
      const recorded = result.current.setEntry('eq_1')
      result.current.setPreamp(-4)
      await recorded
    })
    expect(result.current.snapshot.entryId).toBe('eq_1')
    expect(result.current.snapshot.settings.preampDb).toBe(-4)
    await waitFor(() => expect(mockState.settings.preampDb).toBe(-4))
  })

  it('plays A without changing the EQ it saves', async () => {
    mockState.settings = cut(-9)
    const { result } = renderHook(() => useEq())
    await waitFor(() => expect(result.current.snapshot.settings).toEqual(cut(-9)))
    await act(() => result.current.audition(cut(-2)))
    expect(mockState.settings).toEqual(cut(-9))
    expect(mockState.eqAudition).toEqual(cut(-2))
  })

  it('shows the EQ of the output that starts to play', async () => {
    mockState.settings = cut(-9)
    const { result } = renderHook(() => useEq())
    await waitFor(() => expect(result.current.snapshot.settings).toEqual(cut(-9)))

    act(() => playOn('out-builtin'))
    await waitFor(() => expect(result.current.snapshot.output).toBe('out-builtin'))
    expect(result.current.snapshot.settings).toEqual(defaultSettings())
  })

  it('keeps an unfinished drag on the output it was made for', async () => {
    mockState.settings = cut(-9)
    const { result } = renderHook(() => useEq())
    await waitFor(() => expect(result.current.snapshot.settings).toEqual(cut(-9)))
    const drag = result.current.previewBand
    act(() => drag(0, { gainDb: -3 }))

    act(() => playOn('out-builtin'))
    await waitFor(() => expect(result.current.snapshot.output).toBe('out-builtin'))
    // The pointer still moves over the graph of the output before.
    act(() => drag(0, { gainDb: 12 }))
    await act(() => Promise.resolve(result.current.commitBands()))

    expect(soundOf('out-main').eq).toEqual(cut(-3))
    expect(soundOf('out-builtin').eq).toEqual(defaultSettings())
    expect(result.current.snapshot.settings).toEqual(defaultSettings())
  })

  it('edits a viewed output that does not play', async () => {
    const { result } = renderHook(() => useEq('out-builtin'))
    await waitFor(() => expect(result.current.snapshot.output).toBe('out-builtin'))
    act(() => result.current.setPreamp(-5))
    await waitFor(() => expect(soundOf('out-builtin').eq.preampDb).toBe(-5))
    expect(mockState.playing).toBe('out-main')
    expect(mockState.settings).toEqual(defaultSettings())

    act(() => playOn('out-hdmi'))
    await act(() => result.current.refresh())
    expect(result.current.snapshot.output).toBe('out-builtin')
  })

  it('sends the last edit to its output when the view changes', async () => {
    const { result, rerender } = renderHook(({ viewed }) => useEq(viewed), {
      initialProps: { viewed: null as string | null },
    })
    await waitFor(() => expect(result.current.snapshot.output).toBe('out-main'))
    act(() => result.current.setPreamp(-7))
    rerender({ viewed: 'out-builtin' })
    await waitFor(() => expect(result.current.snapshot.output).toBe('out-builtin'))
    expect(soundOf('out-main').eq.preampDb).toBe(-7)
    expect(result.current.snapshot.settings.preampDb).toBe(0)
  })

  it('says when the last edit of the output before could not be saved', async () => {
    const { result } = renderHook(() => useEq())
    await waitFor(() => expect(result.current.snapshot.output).toBe('out-main'))
    const failed = vi.spyOn(api, 'setSettings').mockRejectedValueOnce(new Error('disk full'))
    act(() => result.current.previewBand(0, { gainDb: 1 }))
    act(() => playOn('out-builtin'))
    await waitFor(() => expect(result.current.toast).toEqual({ text: 'disk full', tone: 'error' }))
    failed.mockRestore()
  })

  it('shows the EQ that plays again when an edit is refused', async () => {
    mockState.settings = cut(-9)
    const { result } = renderHook(() => useEq())
    await waitFor(() => expect(result.current.snapshot.settings).toEqual(cut(-9)))
    const refused = vi.spyOn(api, 'setSettings').mockRejectedValueOnce(new Error('disk full'))
    act(() => result.current.setPreamp(-4))
    expect(result.current.snapshot.settings.preampDb).toBe(-4)
    await waitFor(() => expect(result.current.toast).toEqual({ text: 'disk full', tone: 'error' }))
    await waitFor(() => expect(result.current.snapshot.settings).toEqual(cut(-9)))
    expect(result.current.toast.tone).toBe('error')
    refused.mockRestore()
  })
})
