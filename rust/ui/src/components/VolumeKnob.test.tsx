import { fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { useState } from 'react'
import { describe, expect, it, vi } from 'vitest'
import { VolumeKnob } from './VolumeKnob'

function Harness({ initial = 50 }: { initial?: number }) {
  const [value, setValue] = useState(initial)
  return (
    <>
      <VolumeKnob value={value} onChange={setValue} ariaLabel="Master volume" hint={undefined} />
      <output data-testid="value">{value}</output>
    </>
  )
}

describe('VolumeKnob', () => {
  it('exposes slider ARIA and the numeric readout', () => {
    render(<Harness initial={68} />)
    const slider = screen.getByRole('slider', { name: 'Master volume' })
    expect(slider).toHaveAttribute('aria-valuemin', '0')
    expect(slider).toHaveAttribute('aria-valuemax', '100')
    expect(slider).toHaveAttribute('aria-valuenow', '68')
    expect(slider).toHaveAttribute('aria-valuetext', '68 percent')
    expect(screen.getByRole('textbox', { name: 'Master volume value' })).toHaveValue('68')
  })

  it('steps with arrows, pages and Home/End', () => {
    render(<Harness initial={50} />)
    const slider = screen.getByRole('slider', { name: 'Master volume' })
    fireEvent.keyDown(slider, { key: 'ArrowUp' })
    expect(slider).toHaveAttribute('aria-valuenow', '51')
    fireEvent.keyDown(slider, { key: 'ArrowDown' })
    expect(slider).toHaveAttribute('aria-valuenow', '50')
    fireEvent.keyDown(slider, { key: 'PageUp' })
    expect(slider).toHaveAttribute('aria-valuenow', '55')
    fireEvent.keyDown(slider, { key: 'PageDown' })
    expect(slider).toHaveAttribute('aria-valuenow', '50')
    fireEvent.keyDown(slider, { key: 'End' })
    expect(slider).toHaveAttribute('aria-valuenow', '100')
    fireEvent.keyDown(slider, { key: 'Home' })
    expect(slider).toHaveAttribute('aria-valuenow', '0')
  })

  const field = () => screen.getByRole('textbox', { name: 'Master volume value' })

  it('sends a number typed in the field on Enter or blur, not on each key', () => {
    const onChange = vi.fn()
    render(<VolumeKnob value={50} onChange={onChange} ariaLabel="Master volume" />)
    fireEvent.focus(field())
    fireEvent.change(field(), { target: { value: '4' } })
    fireEvent.change(field(), { target: { value: '42' } })
    expect(onChange).not.toHaveBeenCalled()
    fireEvent.blur(field())
    expect(onChange.mock.calls).toEqual([[42]])
  })

  it('sends the typed number once on Enter, and nothing on Escape', async () => {
    const user = userEvent.setup()
    render(<Harness initial={50} />)
    const slider = screen.getByRole('slider', { name: 'Master volume' })
    await user.clear(field())
    await user.type(field(), '42{Enter}')
    expect(slider).toHaveAttribute('aria-valuenow', '42')
    expect(slider).toHaveAttribute('aria-valuetext', '42 percent')
    await user.clear(field())
    await user.type(field(), '90{Escape}')
    expect(field()).not.toHaveFocus()
    expect(field()).toHaveValue('42')
    expect(slider).toHaveAttribute('aria-valuenow', '42')
  })

  it('takes no number above 100 in the field', async () => {
    const user = userEvent.setup()
    render(<Harness initial={50} />)
    await user.clear(field())
    await user.type(field(), '255')
    expect(field()).toHaveValue('25')
    await user.keyboard('{Enter}')
    expect(screen.getByTestId('value')).toHaveTextContent('25')
  })

  it('drops the decimals of a typed number, and steps from it', () => {
    const onChange = vi.fn()
    render(<VolumeKnob value={60} onChange={onChange} ariaLabel="Master volume" />)
    fireEvent.change(field(), { target: { value: '2.5' } })
    expect(field()).toHaveValue('2')
    fireEvent.keyDown(field(), { key: 'ArrowDown' })
    expect(onChange.mock.calls).toEqual([[1]])
  })

  it('does not send an old number when the field is only visited', () => {
    const onChange = vi.fn()
    const knob = (value: number) => (
      <VolumeKnob value={value} onChange={onChange} ariaLabel="Master volume" />
    )
    const { rerender } = render(knob(80))
    fireEvent.focus(field())
    // The volume keys turn it down meanwhile.
    rerender(knob(20))
    fireEvent.blur(field())
    expect(onChange).not.toHaveBeenCalled()
  })

  it('accepts digit typing while the knob itself is focused', () => {
    render(<Harness initial={10} />)
    const slider = screen.getByRole('slider', { name: 'Master volume' })
    fireEvent.keyDown(slider, { key: '7' })
    expect(slider).toHaveAttribute('aria-valuenow', '7')
    fireEvent.keyDown(slider, { key: '5' })
    expect(slider).toHaveAttribute('aria-valuenow', '75')
  })

  /** What the knob sends for keys typed in quick succession. */
  function sent(...keys: { key: string; repeat?: boolean; ctrlKey?: boolean }[]) {
    const onChange = vi.fn()
    render(<VolumeKnob value={10} onChange={onChange} ariaLabel="Master volume" />)
    const slider = screen.getByRole('slider', { name: 'Master volume' })
    keys.forEach((key) => fireEvent.keyDown(slider, key))
    return onChange.mock.calls.flat() as number[]
  }

  it('starts a new number with the digit that would pass 100', () => {
    expect(sent({ key: '3' }, { key: '0' }, { key: '2' }, { key: '5' })).toEqual([3, 30, 2, 25])
  })

  it('counts a held digit once', () => {
    const held = { key: '5', repeat: true }
    expect(sent({ key: '5' }, held, held, held)).toEqual([5])
  })

  it('does not join digits across another change of the volume', () => {
    expect(sent({ key: '9' }, { key: 'ArrowDown' }, { key: '5' })).toEqual([9, 8, 5])
  })

  it('leaves the shortcuts for the tabs alone', () => {
    expect(sent({ key: '7', ctrlKey: true })).toEqual([])
  })
})
