import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { VolumeKeysAccess } from './VolumeKeysAccess'

const steps = () => screen.getAllByRole('listitem').map((item) => item.textContent)

describe('VolumeKeysAccess', () => {
  it('asks for the small permission to listen and mentions the restart', () => {
    render(<VolumeKeysAccess permission="inputMonitoring" />)
    expect(steps()).toEqual([
      'Press Allow. System Settings opens Input Monitoring.',
      'Switch Neutrafi on in the list. macOS may ask for Touch ID or your password.',
      'Press Quit & Reopen when macOS offers it. Neutrafi hears the keys after it starts again.',
    ])
    expect(screen.getByText(/never to what you type/)).toBeInTheDocument()
    expect(screen.queryByText(/control your whole Mac/)).not.toBeInTheDocument()
  })

  it('names the switch of macOS before 27.3', () => {
    const { rerender } = render(<VolumeKeysAccess permission="accessibility" />)
    expect(steps()).toEqual([
      'Press Allow. macOS asks, and System Settings opens Accessibility.',
      'Switch Neutrafi on in the list. macOS may ask for Touch ID or your password.',
    ])
    rerender(<VolumeKeysAccess permission="deviceControl" />)
    expect(steps()[0]).toContain('opens Device Control and Data Access.')
  })

  it('gives the longer way of macOS 27.3, which has no switch', () => {
    render(<VolumeKeysAccess permission="override" />)
    expect(steps()).toEqual([
      'Press Allow. System Settings opens System & App Protection Override.',
      'Press +, then choose Neutrafi under Recently Requested.',
      'Press Override System Protections, then press OK on each of the five warnings.',
      'Press Allow System & App Protection Override, then use Touch ID or your password.',
    ])
  })

  it('says what Apple warns about and what works without it', () => {
    render(<VolumeKeysAccess permission="override" />)
    expect(screen.getByText(/lets an app control your whole Mac/)).toHaveTextContent(
      /only for the volume keys\. Without it, the volume keys still work on outputs with their own volume\./,
    )
  })
})
