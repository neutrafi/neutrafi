import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ParametricPanel } from './ParametricPanel'

describe('ParametricPanel', () => {
  it('adds a band and edits its type', () => {
    const onChange = vi.fn()
    const onAdd = vi.fn()
    const { rerender } = render(
      <ParametricPanel bands={[]} onChange={onChange} onAdd={onAdd} onRemove={vi.fn()} />,
    )
    fireEvent.click(screen.getByText('+ Add band'))
    expect(onAdd).toHaveBeenCalledTimes(1)

    rerender(
      <ParametricPanel
        bands={[
          { enabled: true, kind: 'peaking', frequencyHz: 1000, gainDb: 2, q: 1, channel: 'both' },
        ]}
        onChange={onChange}
        onAdd={onAdd}
        onRemove={vi.fn()}
      />,
    )
    fireEvent.change(screen.getByLabelText('Band 1 type'), { target: { value: 'lowShelf' } })
    expect(onChange).toHaveBeenCalledWith(0, { kind: 'lowShelf' })
  })
})
