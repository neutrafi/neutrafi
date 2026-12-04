import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import App from './App'

describe('App', () => {
  it('renders the Daylight Studio shell with the Home surface', async () => {
    render(<App />)
    expect(await screen.findByRole('heading', { name: 'Home' })).toBeInTheDocument()
    expect(screen.getByRole('tablist', { name: 'Sections' })).toBeInTheDocument()
    expect(screen.getByRole('tab', { name: 'Home' })).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByRole('slider', { name: 'Master volume' })).toHaveAttribute(
      'aria-valuenow',
      '68',
    )
    expect(screen.getByTestId('status-badge')).toHaveTextContent('Correction on')
    expect(screen.getByRole('tab', { name: 'Settings' })).toBeInTheDocument()
  })

  it('switches to the Sound tab and adds a band from the inspector empty state', async () => {
    render(<App />)
    fireEvent.click(await screen.findByRole('tab', { name: 'Sound' }))
    expect(await screen.findByRole('heading', { name: 'Sound' })).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Graphic' }))
    expect(screen.getByText('Graphic EQ')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Parametric' }))
    const addBand = await screen.findByRole('button', { name: /add band/i })
    fireEvent.click(addBand)
    expect(await screen.findByRole('heading', { name: 'Band 1' })).toBeInTheDocument()
    expect(screen.getByLabelText('Type')).toBeInTheDocument()
  })

  it('bypassing from the Home surface never turns Correction off', async () => {
    render(<App />)
    const switchControl = await screen.findByRole('switch', { name: 'Correction' })
    expect(switchControl).toBeChecked()
    const bypass = screen.getByTestId('bypass-button')
    fireEvent.pointerDown(bypass)
    expect(screen.getByTestId('status-badge')).toHaveTextContent('Bypassed')
    expect(screen.getByTestId('correction-status')).toHaveTextContent('Bypassed')
    fireEvent.pointerUp(bypass)
    expect(switchControl).toBeChecked()
    expect(screen.getByTestId('correction-status')).toHaveTextContent('Correction on')
  })

  it('persists appearance across a remount through localStorage', async () => {
    const { unmount } = render(<App />)
    fireEvent.click(await screen.findByRole('tab', { name: 'Settings' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Dark' }))
    expect(document.documentElement.dataset.theme).toBe('dark')
    expect(document.documentElement.dataset.mode).toBe('dark')
    unmount()
    render(<App />)
    expect(await screen.findByRole('tab', { name: 'Settings' })).toBeInTheDocument()
    expect(document.documentElement.dataset.theme).toBe('dark')
  })
})
