import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { AppearanceProvider } from './AppearanceProvider'
import { ResponseCurve } from './ResponseCurve'

const curve = (db: number) => [
  { hz: 20, db },
  { hz: 20_000, db },
]

describe('ResponseCurve', () => {
  it('names left and right only when each side has its own line', () => {
    const { rerender } = render(<ResponseCurve response={curve(3)} />, {
      wrapper: AppearanceProvider,
    })
    expect(screen.queryByText('Left')).not.toBeInTheDocument()

    rerender(<ResponseCurve response={curve(3)} responseRight={curve(-3)} />)
    expect(screen.getByText('Left')).toBeInTheDocument()
    expect(screen.getByText('Right')).toBeInTheDocument()
    expect(screen.getByText(/Lines are left and right/)).toBeInTheDocument()
  })
})
