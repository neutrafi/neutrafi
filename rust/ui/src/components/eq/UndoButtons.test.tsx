import { fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { UndoButtons } from './UndoButtons'

const MAC = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)'
const LINUX = 'Mozilla/5.0 (X11; Linux x86_64)'

function show(userAgent: string, can: { canUndo?: boolean; canRedo?: boolean } = {}) {
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(userAgent)
  const calls = { onUndo: vi.fn(), onRedo: vi.fn() }
  render(
    <>
      <UndoButtons canUndo canRedo {...can} {...calls} />
      <input aria-label="Preamp" type="number" />
      <input aria-label="Gain" type="range" />
    </>,
  )
  return calls
}

describe('UndoButtons', () => {
  afterEach(() => vi.restoreAllMocks())

  it('answers to the keys of Linux and Windows', () => {
    const { onUndo, onRedo } = show(LINUX)
    fireEvent.keyDown(document.body, { key: 'z', ctrlKey: true })
    // A Cyrillic keyboard.
    fireEvent.keyDown(document.body, { key: 'я', code: 'KeyZ', ctrlKey: true })
    expect(onUndo).toHaveBeenCalledTimes(2)
    fireEvent.keyDown(document.body, { key: 'Z', ctrlKey: true, shiftKey: true })
    fireEvent.keyDown(document.body, { key: 'y', ctrlKey: true })
    expect(onRedo).toHaveBeenCalledTimes(2)

    fireEvent.keyDown(document.body, { key: 'z' })
    fireEvent.keyDown(document.body, { key: 'z', metaKey: true })
    fireEvent.keyDown(document.body, { key: 'z', ctrlKey: true, altKey: true })
    expect(onUndo).toHaveBeenCalledTimes(2)
  })

  it('answers to the keys of macOS', () => {
    const { onUndo, onRedo } = show(MAC)
    fireEvent.keyDown(document.body, { key: 'z', metaKey: true })
    fireEvent.keyDown(document.body, { key: 'z', metaKey: true, shiftKey: true })
    fireEvent.keyDown(document.body, { key: 'z', ctrlKey: true })
    expect(onUndo).toHaveBeenCalledTimes(1)
    expect(onRedo).toHaveBeenCalledTimes(1)
    expect(screen.getByRole('button', { name: 'Undo' })).toHaveAttribute('title', 'Undo (⌘Z)')
  })

  it('leaves a text field and an open dialog alone', () => {
    const { onUndo } = show(LINUX)
    const inField = fireEvent.keyDown(screen.getByLabelText('Preamp'), { key: 'z', ctrlKey: true })
    // Not cancelled, so the field still has its own undo.
    expect(inField).toBe(true)
    expect(onUndo).not.toHaveBeenCalled()
    fireEvent.keyDown(screen.getByLabelText('Gain'), { key: 'z', ctrlKey: true })
    expect(onUndo).toHaveBeenCalledTimes(1)

    render(<div role="dialog" aria-modal="true" />)
    fireEvent.keyDown(document.body, { key: 'z', ctrlKey: true })
    expect(onUndo).toHaveBeenCalledTimes(1)
  })

  it('says when there is nothing to undo, and keeps the focus', () => {
    const { onUndo, onRedo } = show(LINUX, { canUndo: false })
    const undo = screen.getByRole('button', { name: 'Undo' })
    undo.focus()
    expect(undo).toHaveFocus()
    expect(undo).toHaveAttribute('aria-disabled', 'true')
    expect(undo).toHaveAttribute('title', 'Nothing to undo')
    fireEvent.click(undo)
    fireEvent.keyDown(document.body, { key: 'z', ctrlKey: true })
    expect(onUndo).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Redo' }))
    expect(onRedo).toHaveBeenCalledTimes(1)
  })
})
