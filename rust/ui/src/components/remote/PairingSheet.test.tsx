import { render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { resetMockBackend } from '@/lib/mock'
import { PairingSheet } from './PairingSheet'

describe('PairingSheet', () => {
  beforeEach(() => {
    resetMockBackend()
  })
  afterEach(() => {
    window.history.replaceState({}, '', '/')
  })

  it('on Windows says the firewall may ask to allow Neutrafi, and that Remote needs it', async () => {
    window.history.replaceState({}, '', '/?platform=win')
    render(<PairingSheet variant="pair" onClose={() => {}} />)
    expect(await screen.findByText(/the firewall may ask to allow Neutrafi/)).toBeInTheDocument()
    expect(screen.getByText(/Remote needs that access/)).toBeInTheDocument()
  })

  it('on macOS shows no firewall line and the close button says pairing', async () => {
    window.history.replaceState({}, '', '/?platform=mac')
    render(<PairingSheet variant="pair" onClose={() => {}} />)
    expect(await screen.findByRole('button', { name: 'Close pairing' })).toBeInTheDocument()
    expect(screen.queryByText(/the firewall may ask/)).not.toBeInTheDocument()
  })
})
