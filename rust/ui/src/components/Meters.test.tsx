import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { HeadroomMeter, HEADROOM_EMPTY } from './Meters'

describe('HeadroomMeter', () => {
  it('shows the live whole-chain headroom as a negative dB reduction', () => {
    render(<HeadroomMeter headroomDb={-6.04} />)
    expect(screen.getByTestId('headroom-value').textContent).toBe('−6.0 dB')
    const meter = screen.getByRole('meter', { name: 'Headroom' })
    expect(meter.getAttribute('aria-valuenow')).toBe('6')
    expect(meter.getAttribute('aria-valuetext')).toBe('Headroom −6.0 dB')
  })

  it('shows zero without a sign when nothing is reduced', () => {
    render(<HeadroomMeter headroomDb={0} />)
    expect(screen.getByTestId('headroom-value').textContent).toBe('0.0 dB')
  })

  it('shows a neutral em dash and no fill when there is no snapshot', () => {
    const { container } = render(<HeadroomMeter headroomDb={null} />)
    expect(screen.getByTestId('headroom-value').textContent).toBe(HEADROOM_EMPTY)
    expect(screen.getByTestId('headroom-value').textContent).not.toMatch(/\d/)
    const meter = screen.getByRole('meter', { name: 'Headroom' })
    expect(meter.hasAttribute('aria-valuenow')).toBe(false)
    expect(meter.getAttribute('aria-valuetext')).toBe('Headroom unavailable')
    expect(container.querySelector('[style*="width"]')).toBeNull()
  })

  it('carries the clip-safety tooltip', () => {
    const { container } = render(<HeadroomMeter headroomDb={-3} compact />)
    expect(container.firstElementChild?.getAttribute('title')).toBe(
      'Automatic level reduction so boosts never clip.',
    )
  })
})
