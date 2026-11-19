import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { resetMockBackend } from '@/lib/mock'
import { PhoneHandoff } from '@/pages/calibrate/PhoneHandoff'

describe('PhoneHandoff', () => {
  beforeEach(() => {
    resetMockBackend()
  })

  it('starts a survey, pairs in the browser mock and tracks each position', async () => {
    const user = userEvent.setup()
    const onClose = vi.fn()
    render(<PhoneHandoff name="Studio room" pointCount={9} onClose={onClose} />)

    expect(await screen.findByTestId('phone-handoff-code')).toHaveTextContent('428 137')
    expect(await screen.findByText('Waiting for your phone…')).toBeInTheDocument()
    expect(screen.getByTestId('phone-position-1')).toHaveTextContent('Current')
    expect(screen.getByTestId('phone-position-2')).toHaveTextContent('Pending')
    expect(screen.getByTestId('phone-handoff-count')).toHaveTextContent('0 / 9 captured')

    await user.click(screen.getByRole('button', { name: 'Simulate pairing' }))
    expect(await screen.findByText('Pixel 8 connected')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Simulate capture' }))
    await waitFor(() =>
      expect(screen.getByTestId('phone-handoff-count')).toHaveTextContent('1 / 9 captured'),
    )
    expect(screen.getByTestId('phone-position-1')).toHaveTextContent('Captured')
    expect(screen.getByTestId('phone-position-2')).toHaveTextContent('Current')

    await user.click(screen.getByRole('button', { name: 'Continue on desktop' }))
    expect(onClose).toHaveBeenCalled()
  })

  it('can stop the survey from the sheet', async () => {
    const user = userEvent.setup()
    const onClose = vi.fn()
    render(<PhoneHandoff onClose={onClose} />)
    await screen.findByTestId('phone-handoff-code')
    await user.click(screen.getByRole('button', { name: 'Stop survey' }))
    expect(onClose).toHaveBeenCalled()
  })
})
