import { act, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'
import { defaultBand, defaultSettings } from '@/lib/eq'
import { resetMockBackend } from '@/lib/mock'
import { mockState } from '@/lib/mock/mockState'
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
})
