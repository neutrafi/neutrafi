import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ParametricPanel } from './ParametricPanel'

describe('ParametricPanel', () => {
  it('adds a band, renders its controls and removes it', () => {
    const onChange = vi.fn()
    const onAdd = vi.fn()
    const onRemove = vi.fn()
    const { rerender } = render(
      <ParametricPanel bands={[]} onChange={onChange} onAdd={onAdd} onRemove={onRemove} />,
    )
    fireEvent.click(screen.getByRole('button', { name: /add band/i }))
    expect(onAdd).toHaveBeenCalledTimes(1)

    rerender(
      <ParametricPanel
        bands={[
          {
            enabled: true,
            kind: 'peaking',
            frequencyHz: 1000,
            gainDb: 2,
            q: 1,
            channel: 'both',
          },
        ]}
        onChange={onChange}
        onAdd={onAdd}
        onRemove={onRemove}
      />,
    )
    expect(screen.getByLabelText('Band 1 type')).toBeInTheDocument()
    expect(screen.getByLabelText('Band 1 frequency')).toHaveValue(1000)
    fireEvent.click(screen.getByLabelText('Remove band 1'))
    expect(onRemove).toHaveBeenCalledWith(0)
  })
})
