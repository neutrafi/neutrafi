import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import App from './App'

describe('App', () => {
  it('loads the preview and renders the EQ surface', async () => {
    render(<App />)
    expect(await screen.findByText('Start system audio')).toBeInTheDocument()
    expect(screen.getByText('Graphic EQ')).toBeInTheDocument()
    expect(screen.getAllByRole('slider').length).toBeGreaterThanOrEqual(10)
  })

  it('adds a parametric band from the empty state', async () => {
    render(<App />)
    await screen.findByRole('button', { name: /add band/i })
    fireEvent.click(screen.getByRole('button', { name: /add band/i }))
    expect(await screen.findByLabelText('Band 1 type')).toBeInTheDocument()
  })
})
