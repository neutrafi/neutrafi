import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { GraphicEq } from './GraphicEq'

describe('GraphicEq', () => {
  it('renders ten bands and forwards a change', () => {
    const onChange = vi.fn()
    render(
      <GraphicEq
        settings={{ enabled: true, bandsDb: new Array(10).fill(0) }}
        enabled
        onChange={onChange}
      />,
    )
    expect(screen.getAllByRole('slider')).toHaveLength(10)
    fireEvent.change(screen.getByLabelText('1k Hz gain'), { target: { value: '6' } })
    expect(onChange).toHaveBeenCalledWith(5, 6)
  })
})
