import { fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { clampNumberDraft, NumberInput, parseNumberDraft } from './number-input'

describe('NumberInput', () => {
  it('keeps typed text locally and commits a clamped value on Enter or blur', async () => {
    const user = userEvent.setup()
    const onCommit = vi.fn()
    render(<NumberInput aria-label="Trim" min={-24} max={0} value={-1} onCommit={onCommit} />)
    const input = screen.getByLabelText('Trim')
    await user.clear(input)
    await user.type(input, '-6')
    expect(input).toHaveValue(-6)
    expect(onCommit).not.toHaveBeenCalled()
    await user.keyboard('{Enter}')
    expect(onCommit).toHaveBeenCalledWith(-6)

    await user.clear(input)
    await user.type(input, '-40')
    await user.tab()
    expect(onCommit).toHaveBeenLastCalledWith(-24)
  })

  it('commits an arrow key or spin button step at once', () => {
    const onCommit = vi.fn()
    render(<NumberInput aria-label="Trim" min={-24} max={0} value={-1} onCommit={onCommit} />)
    // A step sends a plain input event without an input type.
    fireEvent.input(screen.getByLabelText('Trim'), { target: { value: '-2' } })
    expect(onCommit).toHaveBeenCalledWith(-2)
  })

  it('restores the last value for nonsense and ignores unchanged values', async () => {
    const user = userEvent.setup()
    const onCommit = vi.fn()
    render(<NumberInput aria-label="Trim" min={-24} max={0} value={-1} onCommit={onCommit} />)
    const input = screen.getByLabelText('Trim')
    await user.clear(input)
    await user.tab()
    expect(input).toHaveValue(-1)
    await user.clear(input)
    await user.type(input, '-1')
    await user.tab()
    expect(onCommit).not.toHaveBeenCalled()
  })

  it('parses and clamps drafts', () => {
    expect(parseNumberDraft(' -6.5 ')).toBe(-6.5)
    expect(parseNumberDraft('-')).toBeNull()
    expect(parseNumberDraft('abc')).toBeNull()
    expect(clampNumberDraft('12', -24, 0)).toBe(0)
    expect(clampNumberDraft('-40', -24, 0)).toBe(-24)
    expect(clampNumberDraft('', -24, 0)).toBeNull()
  })
})
