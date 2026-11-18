import { fireEvent, render, screen } from '@testing-library/react'
import { useState } from 'react'
import { describe, expect, it } from 'vitest'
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

  it('sets the value by typing into the editable numeric field', () => {
    render(<Harness initial={50} />)
    const field = screen.getByRole('textbox', { name: 'Master volume value' })
    fireEvent.focus(field)
    fireEvent.change(field, { target: { value: '42' } })
    expect(screen.getByTestId('value')).toHaveTextContent('42')
    const slider = screen.getByRole('slider', { name: 'Master volume' })
    expect(slider).toHaveAttribute('aria-valuenow', '42')
    expect(slider).toHaveAttribute('aria-valuetext', '42 percent')
  })

  it('clamps typed values to 0–100', () => {
    render(<Harness initial={50} />)
    const field = screen.getByRole('textbox', { name: 'Master volume value' })
    fireEvent.focus(field)
    fireEvent.change(field, { target: { value: '140' } })
    expect(screen.getByTestId('value')).toHaveTextContent('100')
    fireEvent.change(field, { target: { value: '' } })
    fireEvent.blur(field)
    expect(screen.getByTestId('value')).toHaveTextContent('100')
  })

  it('accepts digit typing while the knob itself is focused', () => {
    render(<Harness initial={10} />)
    const slider = screen.getByRole('slider', { name: 'Master volume' })
    fireEvent.keyDown(slider, { key: '7' })
    expect(slider).toHaveAttribute('aria-valuenow', '7')
  })
})
