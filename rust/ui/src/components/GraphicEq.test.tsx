import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { GraphicEq } from './GraphicEq'

describe('GraphicEq', () => {
  it('renders ten bands and forwards a keyboard change', () => {
    const onChange = vi.fn()
    render(
      <GraphicEq
        settings={{ enabled: true, bandsDb: new Array(10).fill(0) }}
        enabled
        onChange={onChange}
      />,
    )
    expect(screen.getAllByRole('slider')).toHaveLength(10)
    fireEvent.keyDown(screen.getByRole('slider', { name: '1k Hz gain' }), {
      key: 'ArrowUp',
      code: 'ArrowUp',
    })
    expect(onChange).toHaveBeenCalled()
    const [index, value] = onChange.mock.calls[0]
    expect(index).toBe(5)
    expect(value).toBeCloseTo(0.1)
  })
})
