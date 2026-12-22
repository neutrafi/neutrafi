import { act, fireEvent, renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'
import { defaultBand, defaultSettings } from '@/lib/eq'
import { resetMockBackend } from '@/lib/mock'
import { mockState } from '@/lib/mock/mockState'
import { editSound, soundOf } from '@/lib/mock/sounds'
import type { GlobalEq } from '@/types'
import { useEq } from './useEq'

function cut(gainDb: number): GlobalEq {
  const eq = defaultSettings()
  eq.parametric.bands = [{ ...defaultBand(), gainDb }]
  return eq
}

async function shownEq(viewed: string | null = null) {
  const hook = renderHook((props: { viewed: string | null }) => useEq(props.viewed), {
    initialProps: { viewed },
  })
  await waitFor(() => expect(hook.result.current.toast.text).not.toBe('Loading…'))
  return hook
}

describe('undo and redo of the EQ', () => {
  beforeEach(() => {
    resetMockBackend()
    mockState.settings = cut(0)
  })

  it('takes a whole drag back, and brings it again', async () => {
    const { result } = await shownEq()
    fireEvent.pointerDown(window)
    for (const gainDb of [-1, -2, -3]) act(() => result.current.previewBand(0, { gainDb }))
    fireEvent.pointerUp(window)
    act(() => result.current.commitBands())
    await waitFor(() => expect(mockState.settings).toEqual(cut(-3)))

    act(() => result.current.undo())
    expect(result.current.snapshot.settings).toEqual(cut(0))
    expect(result.current.canUndo).toBe(false)
    await waitFor(() => expect(mockState.settings).toEqual(cut(0)))
    await waitFor(() => expect(result.current.toast.text).toBe('EQ change undone'))

    act(() => result.current.redo())
    await waitFor(() => expect(mockState.settings).toEqual(cut(-3)))
    expect(result.current.canRedo).toBe(false)
  })

  it('takes back a load with its library entry, an import and a reset', async () => {
    mockState.eqEntryId = 'eq-1'
    const { result } = await shownEq()
    await act(() => result.current.loadEntry(cut(-6), 'eq-2', 'Loaded.'))
    await act(() => result.current.applyApoText('Preamp: -3 dB'))
    const imported = result.current.snapshot.settings
    expect(imported.preampDb).toBe(-3)
    await act(() => result.current.resetAll())
    expect(mockState.settings).toEqual(defaultSettings())

    act(() => result.current.undo())
    await waitFor(() => expect(mockState.settings).toEqual(imported))
    act(() => result.current.undo())
    await waitFor(() => expect(mockState.settings).toEqual(cut(-6)))
    expect(mockState.eqEntryId).toBe('eq-2')
    act(() => result.current.undo())
    await waitFor(() => expect(mockState.settings).toEqual(cut(0)))
    expect(mockState.eqEntryId).toBe('eq-1')
    expect(result.current.snapshot.entryId).toBe('eq-1')
    expect(result.current.canUndo).toBe(false)
  })

  it('cannot go back past a change made elsewhere', async () => {
    const { result } = await shownEq()
    act(() => result.current.setPreamp(-4))
    await waitFor(() => expect(mockState.settings.preampDb).toBe(-4))
    expect(result.current.canUndo).toBe(true)

    act(() => editSound('out-main', { eq: cut(-9) }))
    await waitFor(() => expect(result.current.canUndo).toBe(false))
    act(() => result.current.undo())
    expect(result.current.snapshot.settings).toEqual(cut(-9))
  })

  it('keeps the history when something else of the sound changes', async () => {
    const { result } = await shownEq()
    act(() => result.current.setPreamp(-4))
    await waitFor(() => expect(mockState.settings.preampDb).toBe(-4))
    act(() => editSound('out-main', { correction: null, target: { preset: 'preference' } }))
    await act(() => result.current.refresh())
    expect(result.current.canUndo).toBe(true)
  })

  it('has a history for each output', async () => {
    const { result, rerender } = await shownEq()
    act(() => result.current.setPreamp(-4))
    rerender({ viewed: 'out-builtin' })
    await waitFor(() => expect(result.current.snapshot.output).toBe('out-builtin'))
    expect(result.current.canUndo).toBe(false)
    act(() => result.current.setPreamp(-7))
    act(() => result.current.undo())
    await waitFor(() => expect(soundOf('out-builtin').eq.preampDb).toBe(0))
    expect(mockState.settings.preampDb).toBe(-4)

    rerender({ viewed: null })
    await waitFor(() => expect(result.current.snapshot.output).toBe('out-main'))
    act(() => result.current.undo())
    await waitFor(() => expect(mockState.settings).toEqual(cut(0)))
  })
})
